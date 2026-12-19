//! Instrumentation for a single compilation under Ruby's Coverage module.
//! The plan accompanies an uncached Program. Keeping the positions separate
//! from Inst::Line preserves the locations used by TracePoint and backtraces.

use crate::FuncId;

/// First line/byte column and exclusive last line/byte column.
pub type Span = [u32; 4];

#[derive(Clone, Copy, Default)]
pub struct Modes {
    pub lines: bool,
    pub branches: bool,
    pub methods: bool,
}

#[derive(Clone, Copy, Debug)]
pub enum Counter {
    Line(u32),
    Arm(u32, u32),
    Method,
}

/// Increment just before instruction `inst` (the terminator if inst == len).
#[derive(Clone, Copy, Debug)]
pub struct Point {
    pub block: u32,
    pub inst: u32,
    pub counter: Counter,
}

#[derive(Clone, Debug)]
pub struct Branch {
    pub kind: &'static str,
    pub span: Span,
    pub arms: Vec<(&'static str, Span)>,
}

#[derive(Default)]
pub struct Plan {
    pub modes: Modes,
    /// Indexed by function number, with no entries for trailing functions
    /// that contain no probes.
    pub points: Vec<Vec<Point>>,
    pub branches: Vec<Branch>,
    pub methods: Vec<(FuncId, Span)>,
}

impl Plan {
    pub fn lines(&self) -> Vec<u32> {
        let mut lines: Vec<_> = self.points.iter().flatten().filter_map(|p| match p.counter {
            Counter::Line(n) => Some(n),
            _ => None,
        }).collect();
        lines.sort_unstable();
        lines.dedup();
        lines
    }
}
