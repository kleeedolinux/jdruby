//! Coverage uses statement events, not every change in source location.
//! Record the event immediately before the code that implements it. This
//! also handles empty arms and two arms on the same physical line.

use super::{Lower, Node, Reg};
use jdruby_ir::coverage::{Branch, Counter, Modes, Plan, Point, Span};
use jdruby_syntax::prism::{CallNode, Location, StatementsNode};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Builder {
    plan: Plan,
    last_line: Vec<u32>,
    /// An ensure body can be inlined at several exits. Index by the
    /// original source offsets, before trimming a safe navigation span.
    groups: HashMap<(&'static str, usize, usize), u32>,
    /// CRuby compiles the ensure handler before its protected body.
    /// Keep each region's branch range to assign the same IDs at the end.
    handlers: Vec<(std::ops::Range<usize>, Span)>,
}

fn span(loc: Location<'_>) -> Span {
    let start = loc.start_line().max(1) as u32;
    let col = loc.start_column();
    let bytes = loc.as_slice();
    let mut end = start;
    let mut end_col = col;
    for &b in bytes {
        if b == b'\n' {
            end += 1;
            end_col = 0;
        } else {
            end_col += 1;
        }
    }
    [start, col, end, end_col]
}

fn line(n: &Node<'_>) -> u32 {
    n.location().start_line().max(0) as u32
}

/// A value whose truthiness is known at compile time, including short
/// circuits like `x && false` where x still has to be evaluated.
pub(crate) fn truth(n: &Node<'_>) -> Option<bool> {
    match n {
        Node::NilNode { .. } | Node::FalseNode { .. } => Some(false),
        Node::TrueNode { .. } | Node::IntegerNode { .. } | Node::FloatNode { .. } | Node::LambdaNode { .. }
        | Node::StringNode { .. } | Node::SymbolNode { .. } | Node::RationalNode { .. }
        | Node::ImaginaryNode { .. } | Node::RegularExpressionNode { .. } => Some(true),
        Node::AndNode { .. } => {
            let a = n.as_and_node().unwrap();
            match truth(&a.left()) {
                Some(true) => truth(&a.right()),
                Some(false) => Some(false),
                None => truth(&a.right()).filter(|&r| !r),
            }
        }
        Node::OrNode { .. } => {
            let a = n.as_or_node().unwrap();
            match truth(&a.left()) {
                Some(false) => truth(&a.right()),
                Some(true) => Some(true),
                None => truth(&a.right()).filter(|&r| r),
            }
        }
        _ => None,
    }
}

/// CRuby discards these expressions in a void context. A global or
/// constant lookup can call user code even when its value is discarded.
fn without_effect(n: &Node<'_>) -> bool {
    match n {
        Node::LocalVariableReadNode { .. } | Node::InstanceVariableReadNode { .. }
        | Node::SelfNode { .. } | Node::ItLocalVariableReadNode { .. }
        | Node::SourceFileNode { .. } | Node::SourceLineNode { .. }
        | Node::SourceEncodingNode { .. } => true,
        Node::ArrayNode { .. } => n.as_array_node().unwrap().elements().iter().all(|e| without_effect(&e)),
        Node::HashNode { .. } => n.as_hash_node().unwrap().elements().iter().all(|e| {
            e.as_assoc_node().is_some_and(|a| without_effect(&a.key()) && without_effect(&a.value()))
        }),
        Node::LocalVariableWriteNode { .. } => {
            let w = n.as_local_variable_write_node().unwrap();
            w.value().as_local_variable_read_node().is_some_and(|r| {
                r.depth() == w.depth() && r.name().as_slice() == w.name().as_slice()
            })
        }
        Node::AndNode { .. } | Node::OrNode { .. } => false,
        _ => truth(n).is_some(),
    }
}

/// Assignment starts where the RHS starts. A send, including an attribute
/// writer, starts at its receiver. begin/if have events of their own below.
fn statement_line(n: &Node<'_>) -> Option<u32> {
    let value = match n {
        Node::LocalVariableWriteNode { .. } => n.as_local_variable_write_node().unwrap().value(),
        Node::InstanceVariableWriteNode { .. } => n.as_instance_variable_write_node().unwrap().value(),
        Node::ClassVariableWriteNode { .. } => n.as_class_variable_write_node().unwrap().value(),
        Node::GlobalVariableWriteNode { .. } => n.as_global_variable_write_node().unwrap().value(),
        Node::ConstantWriteNode { .. } => n.as_constant_write_node().unwrap().value(),
        Node::BeginNode { .. } | Node::PreExecutionNode { .. } | Node::ParenthesesNode { .. } => return None,
        Node::IfNode { .. } | Node::UnlessNode { .. } => {
            // A modifier has no line for its body. The statement is marked
            // at the predicate, unless the predicate is folded.
            let (pred, body, unless) = if let Some(i) = n.as_if_node() {
                (i.predicate(), i.statements(), false)
            } else {
                let i = n.as_unless_node().unwrap();
                (i.predicate(), i.statements(), true)
            };
            let body = body?;
            if n.location().start() != body.location().start() {
                return None;
            }
            return match truth(&pred) {
                Some(t) if t == unless => None,
                Some(_) => body.body().first().and_then(|b| statement_line(&b)),
                None => Some(line(&pred)),
            };
        }
        Node::HashNode { .. } => {
            for e in n.as_hash_node().unwrap().elements().iter() {
                if let Some(a) = e.as_assoc_node() {
                    for part in [a.key(), a.value()] {
                        if part.as_call_node().is_some() {
                            return Some(line(&part));
                        }
                    }
                }
            }
            return Some(line(n));
        }
        Node::InterpolatedStringNode { .. } => {
            let s = n.as_interpolated_string_node().unwrap();
            for p in s.parts().iter() {
                if p.as_string_node().is_some_and(|s| s.unescaped().is_empty()) {
                    continue;
                }
                if let Some(seq) = p.as_embedded_statements_node().and_then(|e| e.statements()) {
                    if seq.body().len() == 1 {
                        if let Some(call) = seq.body().first().filter(|c| c.as_call_node().is_some()) {
                            return Some(line(&call));
                        }
                    }
                }
                break;
            }
            return Some(line(n));
        }
        _ => return Some(line(n)),
    };
    statement_line(&value)
}

fn body_span(body: Option<&StatementsNode<'_>>, otherwise: Span) -> Span {
    body.map_or(otherwise, |s| span(s.location()))
}

impl<'pr> Lower<'pr> {
    pub(crate) fn enable_coverage(&mut self, modes: Modes) {
        let plan = Plan { modes, ..Default::default() };
        self.coverage = Some(Box::new(Builder { plan, ..Default::default() }));
    }

    pub(crate) fn take_coverage(&mut self) -> Plan {
        let Builder { mut plan, handlers, .. } = *self.coverage.take().unwrap();
        if handlers.is_empty() {
            return plan;
        }
        // Inner regions were completed first. Preserve their relative
        // order as we move a handler ahead of the body it protects.
        let mut order: Vec<_> = (0..plan.branches.len()).collect();
        for (range, [a, b, c, d]) in handlers {
            order[range].sort_by_key(|&i| {
                let [line, column, ..] = plan.branches[i].span;
                !((a, b)..(c, d)).contains(&(line, column))
            });
        }
        let mut remap = vec![0; order.len()];
        let mut groups: Vec<_> = plan.branches.into_iter().map(Some).collect();
        plan.branches = order.into_iter().enumerate().map(|(i, old)| {
            remap[old] = i as u32;
            groups[old].take().unwrap()
        }).collect();
        for point in plan.points.iter_mut().flatten() {
            if let Counter::Arm(group, _) = &mut point.counter {
                *group = remap[*group as usize];
            }
        }
        plan
    }

    pub(super) fn coverage_handler_start(&self) -> Option<usize> {
        self.coverage.as_ref().filter(|b| b.plan.modes.branches).map(|b| b.plan.branches.len())
    }

    pub(super) fn coverage_handler(&mut self, start: usize, body: Location<'pr>) {
        let b = self.coverage.as_mut().unwrap();
        let end = b.plan.branches.len();
        if end > start + 1 {
            b.handlers.push((start..end, span(body)));
        }
    }

    pub(super) fn coverage_reset_line(&mut self) {
        let fi = self.fs.last().unwrap().id.0 as usize;
        if let Some(last) = self.coverage.as_mut().and_then(|b| b.last_line.get_mut(fi)) {
            *last = 0;
        }
    }

    pub(super) fn coverage_point(&mut self, counter: Counter) {
        let Some(b) = &mut self.coverage else { return };
        let plan = &mut b.plan;
        let f = self.fs.last().unwrap();
        let fi = f.id.0 as usize;
        if plan.points.len() <= fi {
            plan.points.resize_with(fi + 1, Vec::new);
            b.last_line.resize(fi + 1, 0);
        }
        let points = &mut plan.points[fi];
        if let Counter::Line(l) = counter {
            if l == 0 || !plan.modes.lines {
                return;
            }
            // Consecutive statements on one line share a line event,
            // independently in each block, class body and method.
            if b.last_line[fi] == l {
                return;
            }
            b.last_line[fi] = l;
        }
        let inst = f.f.blocks[f.cur].insts.len() as u32;
        points.push(Point { block: f.cur as u32, inst, counter });
    }

    pub(super) fn coverage_statement(&mut self, n: &Node<'pr>, void: bool) {
        if !self.coverage.as_ref().is_some_and(|b| b.plan.modes.lines) || (void && without_effect(n)) {
            return;
        }
        if let Some(l) = statement_line(n) {
            self.coverage_point(Counter::Line(l));
        }
    }

    pub(super) fn coverage_method(&mut self, n: &Node<'pr>) {
        if let Some(b) = self.coverage.as_mut().filter(|b| b.plan.modes.methods) {
            b.plan.methods.push((self.fs.last().unwrap().id, span(n.location())));
            self.coverage_point(Counter::Method);
        }
    }

    pub(super) fn coverage_branch(&mut self, kind: &'static str, loc: Location<'pr>) -> Option<u32> {
        let b = self.coverage.as_mut().filter(|b| b.plan.modes.branches)?;
        let key = (kind, loc.start() as usize, loc.end() as usize);
        if let Some(&i) = b.groups.get(&key) {
            return Some(i);
        }
        let id = b.plan.branches.len() as u32;
        b.groups.insert(key, id);
        b.plan.branches.push(Branch { kind, span: span(loc), arms: Vec::new() });
        Some(id)
    }

    pub(super) fn coverage_arm(&mut self, group: Option<u32>, index: u32, name: &'static str, body: Option<&StatementsNode<'pr>>) {
        if let (Some(p), Some(g)) = (&mut self.coverage, group) {
            let group = &mut p.plan.branches[g as usize];
            if group.arms.len() == index as usize {
                group.arms.push((name, body_span(body, group.span)));
            }
            self.coverage_point(Counter::Arm(g, index));
        }
    }

    /// Safe navigation spans the message and its positional/keyword arguments,
    /// excluding a block. Ruby 4.0 excludes empty and block-only parentheses.
    pub(super) fn coverage_safe_nav(&mut self, call: &CallNode<'pr>) -> Option<u32> {
        let g = self.coverage_branch("&.", call.location())?;
        let group = &mut self.coverage.as_mut().unwrap().plan.branches[g as usize];
        let end = match call.arguments() {
            Some(args) => Some(call.closing_loc().unwrap_or_else(|| args.location())),
            None => call.message_loc(),
        };
        if let Some(loc) = end {
            let end = span(loc);
            group.span[2..].copy_from_slice(&end[2..]);
        }
        group.arms = vec![("then", group.span), ("else", group.span)];
        Some(g)
    }

    pub(super) fn coverage_condition(&mut self, n: &Node<'pr>, pred: &Node<'pr>) -> (Option<u32>, Option<bool>, bool) {
        let folded = truth(pred);
        let (body, other, unless) = if let Some(i) = n.as_if_node() {
            (i.statements(), i.subsequent(), false)
        } else {
            let i = n.as_unless_node().unwrap();
            (i.statements(), i.else_clause().map(|e| e.as_node()), true)
        };
        let modifier = body.as_ref().is_some_and(|s| n.location().start() == s.location().start());
        if !modifier && (folded.is_none() || !without_effect(pred)) {
            self.coverage_point(Counter::Line(line(pred)));
        }
        let group = if folded.is_none() {
            self.coverage_branch(if unless { "unless" } else { "if" }, n.location())
        } else {
            None
        };
        if let Some(g) = group {
            let branch = &mut self.coverage.as_mut().unwrap().plan.branches[g as usize];
            let extent = branch.span;
            let then_arm = ("then", body_span(body.as_ref(), extent));
            let else_arm = ("else", match other {
                Some(e) if e.as_if_node().is_some() => {
                    let mut nested = span(e.location());
                    nested[2..].copy_from_slice(&extent[2..]);
                    nested
                }
                Some(e) => body_span(e.as_else_node().and_then(|e| e.statements()).as_ref(), extent),
                None => extent,
            });
            branch.arms = if unless { vec![else_arm, then_arm] } else { vec![then_arm, else_arm] };
        }
        (group, folded, modifier)
    }

    pub(super) fn coverage_path(&mut self, group: Option<u32>, index: u32, unreachable: bool, emit: impl FnOnce(&mut Self) -> Reg) -> Reg {
        if unreachable {
            // Keep lowering the code for syntax checks and normal IR layout.
            let saved = self.coverage.take();
            // An unreachable access is eliminated before CRuby checks
            // whether eval may address an isolated outer local.
            let isolated = std::mem::take(&mut self.isolated_scopes);
            let eval_accesses = self.eval_accesses.take();
            let discarded = std::mem::replace(&mut self.discarded, true);
            let r = emit(self);
            self.discarded = discarded;
            self.eval_accesses = eval_accesses;
            self.isolated_scopes = isolated;
            self.coverage = saved;
            return r;
        }
        if let Some(g) = group {
            self.coverage_point(Counter::Arm(g, index));
        }
        emit(self)
    }
}

#[cfg(test)]
mod tests {
    use super::{Counter, Modes};
    use crate::{lower, lower_covered, LowerOptions};
    use jdruby_ir::print::print_program;

    #[test]
    fn coverage_points_match_the_uninstrumented_program() {
        let opts = LowerOptions { file: "probe.rb".into(), ..Default::default() };
        let modes = Modes { lines: true, branches: true, methods: true };
        for source in [
            include_str!("../tests/golden/case_in.rb"),
            include_str!("../tests/golden/case_when.rb"),
            include_str!("../tests/golden/rescue_ensure.rb"),
            include_str!("../tests/golden/block_break.rb"),
            include_str!("../tests/golden/params.rb"),
            "def pick(x = raise); x&.first ? 1 : 0; end\n",
            "def f(x) = x\n",
        ] {
            let ordinary = lower(source.as_bytes(), &opts).unwrap();
            let (covered, plan) = lower_covered(source.as_bytes(), &opts, modes).unwrap();
            assert_eq!(print_program(&ordinary), print_program(&covered), "{source}");
            for (fi, points) in plan.points.iter().enumerate() {
                for point in points {
                    let block = &covered.funcs[fi].blocks[point.block as usize];
                    assert!(point.inst as usize <= block.insts.len());
                    match point.counter {
                        Counter::Arm(group, arm) => assert!((arm as usize) < plan.branches[group as usize].arms.len()),
                        Counter::Line(line) => assert!(line > 0 && line as usize <= source.lines().count()),
                        Counter::Method => assert!(plan.methods.iter().any(|(f, _)| f.0 as usize == fi)),
                    }
                }
            }
        }
    }

    #[test]
    fn coverage_preserves_both_ensure_paths_as_one_branch() {
        let src = b"def test(x)\n  raise if x\nensure\n  x&.to_s()\nend\n";
        let modes = Modes { lines: true, branches: true, methods: true };
        let (_, plan) = lower_covered(src, &LowerOptions::default(), modes).unwrap();
        assert_eq!(plan.lines(), [1, 2, 4]);
        assert_eq!(plan.branches.iter().filter(|b| b.kind == "&.").count(), 1);
        assert_eq!(plan.branches[0].kind, "&.");
        assert_eq!(plan.branches[1].kind, "if");
        let points = plan.points.iter().flatten();
        assert_eq!(points.filter(|p| matches!(p.counter, Counter::Line(4))).count(), 2);
    }
}
