//! Capture analysis: which locals of which scope are referenced from an inner
//! closure (block, lambda, or the body of a `for`, which is compiled as a
//! block), and which scopes need a full environment (`binding`, `eval`...).

use jdruby_syntax::prism::{self, Node, Visit};
use std::collections::{HashMap, HashSet};

/// Identity of a scope node: (start offset, node kind tag).
pub type Key = (u32, u8);

pub const K_PROGRAM: u8 = 0;
pub const K_DEF: u8 = 1;
pub const K_CLASS: u8 = 2;
pub const K_MODULE: u8 = 3;
pub const K_SCLASS: u8 = 4;
pub const K_BLOCK: u8 = 5;
pub const K_LAMBDA: u8 = 6;
pub const K_FOR: u8 = 7;
pub const K_END: u8 = 8;

pub fn key(n: &Node<'_>, tag: u8) -> Key {
    (n.location().start(), tag)
}

#[derive(Default)]
pub struct Captures {
    pub captured: HashMap<Key, HashSet<Vec<u8>>>,
    pub full_env: HashSet<Key>,
    /// Scopes that create a block or lambda: `Proc#binding` on it must see
    /// every local of the creating scopes (CRuby: `block.binding.
    /// local_variable_get`, `eval(expr, block.binding)` as used by Rails'
    /// `assert_difference` and `atom_feed`), so all their locals live in the
    /// env. Unlike `full_env` this does not disable optimisations; the
    /// optimiser demotes such slots back to registers when every block of
    /// the function was inlined.
    pub all_locals: HashSet<Key>,
    /// Methods that consume their implicit block with yield or super.
    pub uses_block: HashSet<Key>,
    /// yj6: locals assigned anywhere (by scope owning the local). A
    /// parameter not in here keeps its entry value for the whole call.
    /// A syntactic assignment in a discarded branch still requires storage
    /// but does not count toward the reassignment check for isolated Procs.
    pub written: HashMap<Key, HashMap<Vec<u8>, u8>>,
}

impl Captures {
    /// yj6: a never-assigned local in the env (closures or Proc#binding),
    /// no full env: may stay in a register with a lazily filled env slot.
    /// Also when closures name it (they read it via lowering's LazyBlk path).
    pub fn lazy_blk_ok(&self, k: Key, name: &[u8]) -> bool {
        !self.full_env.contains(&k)
            && (self.all_locals.contains(&k) || self.captured.get(&k).is_some_and(|s| s.contains(name)))
            && !self.written.get(&k).is_some_and(|s| s.contains_key(name))
    }
    pub fn is_captured(&self, k: Key, name: &[u8]) -> bool {
        self.full_env.contains(&k)
            || self.all_locals.contains(&k)
            || self.captured.get(&k).is_some_and(|s| s.contains(name))
    }
}

struct V {
    stack: Vec<(Key, bool)>,
    out: Captures,
    discarded: bool,
}

const FULL_ENV_CALLS: &[&[u8]] = &[b"binding", b"local_variables", b"eval"];
const STRING_EVALS: &[&[u8]] = &[b"instance_eval", b"class_eval", b"module_eval", b"class_exec", b"eval"];

impl V {
    fn access(&mut self, name: &[u8], depth: u32) {
        if self.stack.is_empty() {
            return;
        }
        let mut i = self.stack.len() - 1;
        let mut crossed = false;
        while self.stack[i].1 && i > 0 {
            i -= 1;
            crossed = true;
        }
        for _ in 0..depth {
            if i == 0 {
                return;
            }
            i -= 1;
            while self.stack[i].1 && i > 0 {
                i -= 1;
            }
        }
        if depth > 0 || crossed {
            self.out.captured.entry(self.stack[i].0).or_default().insert(name.to_vec());
        }
    }
    /// An assignment to `name` (also records the access).
    fn write(&mut self, name: &[u8], depth: u32) {
        self.access(name, depth);
        if self.stack.is_empty() {
            return;
        }
        let mut i = self.stack.len() - 1;
        while self.stack[i].1 && i > 0 {
            i -= 1;
        }
        for _ in 0..depth {
            if i == 0 {
                return;
            }
            i -= 1;
            while self.stack[i].1 && i > 0 {
                i -= 1;
            }
        }
        let key = self.stack[i].0;
        let count = self.out.written.entry(key).or_default().entry(name.to_vec()).or_default();
        if !self.discarded {
            *count = (*count + 1).min(2);
        }
    }
    fn mark_full(&mut self) {
        for (k, _) in self.stack.iter().rev() {
            self.out.full_env.insert(*k);
            if !matches!(k.1, K_BLOCK | K_LAMBDA | K_FOR | K_END) {
                break;
            }
        }
    }
    fn mark_implicit_block(&mut self) {
        for (k, _) in self.stack.iter().rev() {
            if k.1 == K_DEF {
                self.out.uses_block.insert(*k);
                break;
            }
            if !matches!(k.1, K_BLOCK | K_LAMBDA | K_FOR | K_END) {
                break;
            }
        }
    }
    /// A block/lambda is created here: its binding sees all enclosing locals.
    fn mark_all(&mut self) {
        if std::env::var("JDRUBY_BLOCK_BINDING_LOCALS").as_deref() == Ok("0") {
            return;
        }
        for (k, _) in self.stack.iter().rev() {
            self.out.all_locals.insert(*k);
            if !matches!(k.1, K_BLOCK | K_LAMBDA | K_FOR | K_END) {
                break;
            }
        }
    }
    fn scoped(&mut self, k: Key, transparent: bool, f: impl FnOnce(&mut Self)) {
        self.stack.push((k, transparent));
        f(self);
        self.stack.pop();
    }
}

impl<'pr> Visit<'pr> for V {
    fn visit_if_node(&mut self, n: &prism::IfNode<'pr>) {
        self.visit(&n.predicate());
        let folded = crate::lower::truth(&n.predicate());
        let saved = self.discarded;
        if let Some(body) = n.statements() {
            self.discarded = saved || folded == Some(false);
            self.visit_statements_node(&body);
        }
        if let Some(other) = n.subsequent() {
            self.discarded = saved || folded == Some(true);
            self.visit(&other);
        }
        self.discarded = saved;
    }
    fn visit_unless_node(&mut self, n: &prism::UnlessNode<'pr>) {
        self.visit(&n.predicate());
        let folded = crate::lower::truth(&n.predicate());
        let saved = self.discarded;
        if let Some(body) = n.statements() {
            self.discarded = saved || folded == Some(true);
            self.visit_statements_node(&body);
        }
        if let Some(other) = n.else_clause() {
            self.discarded = saved || folded == Some(false);
            self.visit_else_node(&other);
        }
        self.discarded = saved;
    }
    fn visit_program_node(&mut self, n: &prism::ProgramNode<'pr>) {
        let k = key(&n.as_node(), K_PROGRAM);
        self.scoped(k, false, |v| prism::visit_program_node(v, n));
    }
    fn visit_def_node(&mut self, n: &prism::DefNode<'pr>) {
        // The receiver of `def recv.x` is evaluated in the outer scope.
        if let Some(r) = n.receiver() {
            self.visit(&r);
        }
        let k = key(&n.as_node(), K_DEF);
        self.scoped(k, false, |v| {
            if let Some(p) = n.parameters() {
                v.visit_parameters_node(&p);
            }
            if let Some(b) = n.body() {
                v.visit(&b);
            }
        });
    }
    fn visit_class_node(&mut self, n: &prism::ClassNode<'pr>) {
        self.visit(&n.constant_path());
        if let Some(s) = n.superclass() {
            self.visit(&s);
        }
        let k = key(&n.as_node(), K_CLASS);
        self.scoped(k, false, |v| {
            if let Some(b) = n.body() {
                v.visit(&b);
            }
        });
    }
    fn visit_module_node(&mut self, n: &prism::ModuleNode<'pr>) {
        self.visit(&n.constant_path());
        let k = key(&n.as_node(), K_MODULE);
        self.scoped(k, false, |v| {
            if let Some(b) = n.body() {
                v.visit(&b);
            }
        });
    }
    fn visit_singleton_class_node(&mut self, n: &prism::SingletonClassNode<'pr>) {
        self.visit(&n.expression());
        let k = key(&n.as_node(), K_SCLASS);
        self.scoped(k, false, |v| {
            if let Some(b) = n.body() {
                v.visit(&b);
            }
        });
    }
    fn visit_block_node(&mut self, n: &prism::BlockNode<'pr>) {
        self.mark_all();
        let k = key(&n.as_node(), K_BLOCK);
        self.scoped(k, false, |v| prism::visit_block_node(v, n));
    }
    fn visit_lambda_node(&mut self, n: &prism::LambdaNode<'pr>) {
        self.mark_all();
        let k = key(&n.as_node(), K_LAMBDA);
        self.scoped(k, false, |v| prism::visit_lambda_node(v, n));
    }
    fn visit_for_node(&mut self, n: &prism::ForNode<'pr>) {
        self.visit(&n.collection());
        let k = key(&n.as_node(), K_FOR);
        self.scoped(k, true, |v| {
            v.visit(&n.index());
            if let Some(s) = n.statements() {
                v.visit_statements_node(&s);
            }
        });
    }
    fn visit_post_execution_node(&mut self, n: &prism::PostExecutionNode<'pr>) {
        let k = key(&n.as_node(), K_END);
        self.scoped(k, true, |v| prism::visit_post_execution_node(v, n));
    }
    fn visit_local_variable_read_node(&mut self, n: &prism::LocalVariableReadNode<'pr>) {
        self.access(n.name().as_slice(), n.depth());
    }
    fn visit_local_variable_write_node(&mut self, n: &prism::LocalVariableWriteNode<'pr>) {
        self.write(n.name().as_slice(), n.depth());
        prism::visit_local_variable_write_node(self, n);
    }
    fn visit_local_variable_target_node(&mut self, n: &prism::LocalVariableTargetNode<'pr>) {
        self.write(n.name().as_slice(), n.depth());
    }
    fn visit_local_variable_and_write_node(&mut self, n: &prism::LocalVariableAndWriteNode<'pr>) {
        self.write(n.name().as_slice(), n.depth());
        prism::visit_local_variable_and_write_node(self, n);
    }
    fn visit_local_variable_or_write_node(&mut self, n: &prism::LocalVariableOrWriteNode<'pr>) {
        self.write(n.name().as_slice(), n.depth());
        prism::visit_local_variable_or_write_node(self, n);
    }
    fn visit_local_variable_operator_write_node(&mut self, n: &prism::LocalVariableOperatorWriteNode<'pr>) {
        self.write(n.name().as_slice(), n.depth());
        prism::visit_local_variable_operator_write_node(self, n);
    }
    fn visit_alias_method_node(&mut self, n: &prism::AliasMethodNode<'pr>) {
        if n.old_name().as_symbol_node().is_some_and(|s| FULL_ENV_CALLS.contains(&s.unescaped())) {
            self.mark_full();
        }
        prism::visit_alias_method_node(self, n);
    }
    fn visit_call_node(&mut self, n: &prism::CallNode<'pr>) {
        let name = n.name().as_slice();
        if n.receiver().is_none() && FULL_ENV_CALLS.contains(&name) {
            self.mark_full();
        } else if STRING_EVALS.contains(&name) && n.block().is_none() && n.arguments().is_some() {
            self.mark_full();
        }
        prism::visit_call_node(self, n);
    }
    fn visit_forwarding_arguments_node(&mut self, _n: &prism::ForwardingArgumentsNode<'pr>) {
        // `...` inside a block reads the method's hidden forwarding locals.
        for nm in [&b"*"[..], b"**", b"&"] {
            self.access_hidden(nm);
        }
    }
    fn visit_yield_node(&mut self, n: &prism::YieldNode<'pr>) {
        self.mark_implicit_block();
        prism::visit_yield_node(self, n);
    }
    fn visit_super_node(&mut self, n: &prism::SuperNode<'pr>) {
        self.mark_implicit_block();
        prism::visit_super_node(self, n);
    }
    fn visit_forwarding_super_node(&mut self, n: &prism::ForwardingSuperNode<'pr>) {
        self.mark_implicit_block();
        // bare `super` in a block reads the method's parameters
        if self.stack.last().is_some_and(|(k, _)| matches!(k.1, K_BLOCK | K_LAMBDA | K_FOR | K_END)) {
            self.mark_full();
        }
        prism::visit_forwarding_super_node(self, n);
    }
    fn visit_flip_flop_node(&mut self, n: &prism::FlipFlopNode<'pr>) {
        // flip-flop state lives in the nearest method scope (like CRuby)
        self.access_hidden(&flip_flop_name(&n.as_node()));
        prism::visit_flip_flop_node(self, n);
    }
    fn visit_splat_node(&mut self, n: &prism::SplatNode<'pr>) {
        if n.expression().is_none() {
            self.access_hidden(b"*");
        }
        prism::visit_splat_node(self, n);
    }
    fn visit_assoc_splat_node(&mut self, n: &prism::AssocSplatNode<'pr>) {
        if n.value().is_none() {
            self.access_hidden(b"**");
        }
        prism::visit_assoc_splat_node(self, n);
    }
    fn visit_block_argument_node(&mut self, n: &prism::BlockArgumentNode<'pr>) {
        if n.expression().is_none() {
            self.access_hidden(b"&");
        }
        prism::visit_block_argument_node(self, n);
    }
}

impl V {
    /// Anonymous parameters (`*`, `**`, `&`, `...`) belong to the nearest
    /// method scope; mark them captured when used from an inner closure.
    fn access_hidden(&mut self, name: &[u8]) {
        let mut depth = 0;
        for (k, _) in self.stack.iter().rev() {
            if !matches!(k.1, K_BLOCK | K_LAMBDA | K_FOR | K_END) {
                break;
            }
            if k.1 != K_FOR && k.1 != K_END {
                depth += 1;
            }
        }
        self.access(name, depth);
    }
}

/// Hidden local holding a flip-flop's state (not a valid identifier).
pub fn flip_flop_name(n: &Node<'_>) -> Vec<u8> {
    format!("%ff{}", n.location().start()).into_bytes()
}

pub fn analyze(root: &Node<'_>) -> Captures {
    let mut v = V { stack: vec![], out: Captures::default(), discarded: false };
    v.visit(root);
    v.out
}
