//! x86-64 encoder: the handful of instructions the baseline tier emits.
//! All memory operands are `[base + disp32]` (one fixed form: simple and
//! good enough); 64-bit operand size unless the name says 32.

pub type Reg = u8;
pub const RAX: Reg = 0;
pub const RCX: Reg = 1;
pub const RDX: Reg = 2;
pub const RBX: Reg = 3;
pub const RSP: Reg = 4;
pub const RBP: Reg = 5;
pub const RSI: Reg = 6;
pub const RDI: Reg = 7;
pub const R8: Reg = 8;
pub const R9: Reg = 9;
pub const R10: Reg = 10;
pub const R11: Reg = 11;
pub const R12: Reg = 12;
pub const R13: Reg = 13;
pub const R14: Reg = 14;
pub const R15: Reg = 15;

/// Condition codes (the low nibble of Jcc / CMOVcc / SETcc).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Cc {
    O = 0,
    NO = 1,
    B = 2,
    AE = 3,
    E = 4,
    NE = 5,
    BE = 6,
    A = 7,
    S = 8,
    NS = 9,
    L = 0xc,
    GE = 0xd,
    LE = 0xe,
    G = 0xf,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Label(u32);

#[derive(Default)]
pub struct Asm {
    pub buf: Vec<u8>,
    labels: Vec<Option<u32>>,
    /// (offset of a rel32 field, target label)
    fix: Vec<(u32, Label)>,
    /// Label jumps emitted in the long form: (start, condition or JMP_ALWAYS);
    /// `relax` shortens those whose target is within a rel8.
    jumps: Vec<(u32, u8)>,
    relaxed: bool,
}

const JMP_ALWAYS: u8 = 0xff;

impl Asm {
    pub fn new() -> Asm {
        Asm::default()
    }
    pub fn len(&self) -> usize {
        self.buf.len()
    }
    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }
    pub fn label(&mut self) -> Label {
        self.labels.push(None);
        Label(self.labels.len() as u32 - 1)
    }
    pub fn bind(&mut self, l: Label) {
        debug_assert!(self.labels[l.0 as usize].is_none());
        self.labels[l.0 as usize] = Some(self.buf.len() as u32);
    }
    /// Resolves label references; panics on an unbound label (a translator
    /// bug).
    pub fn finish(mut self) -> Vec<u8> {
        self.relax();
        for &(at, l) in &self.fix {
            let t = self.labels[l.0 as usize].expect("unbound label");
            let rel = t as i64 - (at as i64 + 4);
            self.buf[at as usize..at as usize + 4].copy_from_slice(&(rel as i32).to_le_bytes());
        }
        self.buf
    }

    /// Branch shortening (cg17, code-size diet): every label jump whose
    /// displacement in the all-long layout fits a rel8 becomes `jcc rel8` /
    /// `jmp rel8` (6 -> 2, 5 -> 2 bytes). Removing bytes only brings any two
    /// points closer, so one pass over the long layout is safe. Rewrites the
    /// buffer, label offsets and fixups; no-op after the first call. Code
    /// offsets (`offset`) taken before `relax` are stale.
    pub fn relax(&mut self) {
        if self.relaxed {
            return;
        }
        self.relaxed = true;
        // fixup index by rel32 position (jumps' rel32 at start + 1 or + 2)
        let mut fix_at: std::collections::HashMap<u32, usize> = std::collections::HashMap::with_capacity(self.fix.len());
        for (i, &(at, _)) in self.fix.iter().enumerate() {
            fix_at.insert(at, i);
        }
        // (start, old length, short opcode, fix index)
        let mut short: Vec<(u32, u32, u8, usize)> = vec![];
        for &(start, cc) in &self.jumps {
            let (len, op) = if cc == JMP_ALWAYS { (5u32, 0xebu8) } else { (6, 0x70 | cc) };
            let fi = fix_at[&(start + len - 4)];
            let Some(t) = self.labels[self.fix[fi].1 .0 as usize] else { continue };
            let rel = t as i64 - (start + len) as i64;
            if (-128..=127).contains(&rel) {
                short.push((start, len, op, fi));
            }
        }
        if short.is_empty() {
            return;
        }
        short.sort_unstable_by_key(|s| s.0);
        // new offset of old offset x: x - savings of shortened jumps before x
        let starts: Vec<u32> = short.iter().map(|s| s.0).collect();
        let mut saved_before: Vec<u32> = Vec::with_capacity(short.len() + 1);
        saved_before.push(0);
        for s in &short {
            let last = *saved_before.last().unwrap();
            saved_before.push(last + s.1 - 2);
        }
        let map = |x: u32| -> u32 {
            let k = starts.partition_point(|&s| s < x);
            x - saved_before[k]
        };
        let mut out = Vec::with_capacity(self.buf.len());
        let mut pos = 0u32;
        let mut dead: Vec<bool> = vec![false; self.fix.len()];
        let mut short_fix: Vec<(u32, Label)> = vec![];
        for &(start, len, op, fi) in &short {
            out.extend_from_slice(&self.buf[pos as usize..start as usize]);
            out.push(op);
            short_fix.push((out.len() as u32, self.fix[fi].1));
            out.push(0);
            dead[fi] = true;
            pos = start + len;
        }
        out.extend_from_slice(&self.buf[pos as usize..]);
        for l in self.labels.iter_mut() {
            if let Some(x) = l {
                *x = map(*x);
            }
        }
        let mut fix = Vec::with_capacity(self.fix.len());
        for (i, &(at, l)) in self.fix.iter().enumerate() {
            if !dead[i] {
                fix.push((map(at), l));
            }
        }
        self.fix = fix;
        self.buf = out;
        // rel8 fields: patched here (labels final)
        for (at, l) in short_fix {
            let t = self.labels[l.0 as usize].expect("unbound label");
            let rel = t as i64 - (at as i64 + 1);
            debug_assert!((-128..=127).contains(&rel));
            self.buf[at as usize] = rel as i8 as u8;
        }
        self.jumps.clear();
    }

    fn b(&mut self, x: u8) {
        self.buf.push(x);
    }
    fn d32(&mut self, x: i32) {
        self.buf.extend_from_slice(&x.to_le_bytes());
    }
    fn rex(&mut self, w: bool, reg: Reg, rm: Reg, force: bool) {
        let r = 0x40 | ((w as u8) << 3) | ((reg >> 3) << 2) | (rm >> 3);
        if r != 0x40 || force {
            self.b(r);
        }
    }
    /// ModRM register-direct.
    fn rr(&mut self, reg: Reg, rm: Reg) {
        self.b(0xc0 | ((reg & 7) << 3) | (rm & 7));
    }
    /// ModRM `[base + disp]` (disp8 form when it fits).
    fn mem(&mut self, reg: Reg, base: Reg, disp: i32) {
        let short = (-128..=127).contains(&disp);
        self.b(if short { 0x40 } else { 0x80 } | ((reg & 7) << 3) | (base & 7));
        if base & 7 == 4 {
            self.b(0x24); // SIB: no index, base = rsp/r12
        }
        if short {
            self.b(disp as i8 as u8);
        } else {
            self.d32(disp);
        }
    }
    fn fits8(x: i32) -> bool {
        (-128..=127).contains(&x)
    }
    fn op_rr(&mut self, op: u8, reg: Reg, rm: Reg) {
        self.rex(true, reg, rm, false);
        self.b(op);
        self.rr(reg, rm);
    }

    pub fn mov_rr(&mut self, dst: Reg, src: Reg) {
        self.op_rr(0x89, src, dst);
    }
    /// dst = imm (shortest form).
    pub fn mov_ri(&mut self, dst: Reg, imm: u64) {
        if imm <= u32::MAX as u64 {
            self.rex(false, 0, dst, false);
            self.b(0xb8 + (dst & 7));
            self.d32(imm as u32 as i32);
        } else if (imm as i64) >= i32::MIN as i64 && (imm as i64) <= i32::MAX as i64 {
            self.rex(true, 0, dst, false);
            self.b(0xc7);
            self.rr(0, dst);
            self.d32(imm as i64 as i32);
        } else {
            self.rex(true, 0, dst, false);
            self.b(0xb8 + (dst & 7));
            self.buf.extend_from_slice(&imm.to_le_bytes());
        }
    }
    /// dst = [base + disp]
    pub fn load(&mut self, dst: Reg, base: Reg, disp: i32) {
        self.rex(true, dst, base, false);
        self.b(0x8b);
        self.mem(dst, base, disp);
    }
    /// dst = zero-extended u32 [base + disp]
    pub fn load32(&mut self, dst: Reg, base: Reg, disp: i32) {
        self.rex(false, dst, base, false);
        self.b(0x8b);
        self.mem(dst, base, disp);
    }
    /// [base + disp] = src
    pub fn store(&mut self, base: Reg, disp: i32, src: Reg) {
        self.rex(true, src, base, false);
        self.b(0x89);
        self.mem(src, base, disp);
    }
    /// qword [base + disp] = sign-extended imm
    pub fn store_i32(&mut self, base: Reg, disp: i32, imm: i32) {
        self.rex(true, 0, base, false);
        self.b(0xc7);
        self.mem(0, base, disp);
        self.d32(imm);
    }
    /// dword [base + disp] = imm
    pub fn store32_i(&mut self, base: Reg, disp: i32, imm: u32) {
        self.rex(false, 0, base, false);
        self.b(0xc7);
        self.mem(0, base, disp);
        self.d32(imm as i32);
    }
    pub fn lea(&mut self, dst: Reg, base: Reg, disp: i32) {
        self.rex(true, dst, base, false);
        self.b(0x8d);
        self.mem(dst, base, disp);
    }
    pub fn add_rr(&mut self, dst: Reg, src: Reg) {
        self.op_rr(0x01, src, dst);
    }
    pub fn sub_rr(&mut self, dst: Reg, src: Reg) {
        self.op_rr(0x29, src, dst);
    }
    pub fn and_rr(&mut self, dst: Reg, src: Reg) {
        self.op_rr(0x21, src, dst);
    }
    pub fn cmp_rr(&mut self, a: Reg, b: Reg) {
        self.op_rr(0x39, b, a);
    }
    pub fn test_rr(&mut self, a: Reg, b: Reg) {
        self.op_rr(0x85, b, a);
    }
    pub fn imul_rr(&mut self, dst: Reg, src: Reg) {
        self.rex(true, dst, src, false);
        self.b(0x0f);
        self.b(0xaf);
        self.rr(dst, src);
    }
    fn grp1_ri(&mut self, ext: u8, r: Reg, imm: i32) {
        self.rex(true, 0, r, false);
        if Self::fits8(imm) {
            self.b(0x83);
            self.rr(ext, r);
            self.b(imm as i8 as u8);
        } else {
            self.b(0x81);
            self.rr(ext, r);
            self.d32(imm);
        }
    }
    /// group-1 op `ext` of [base + disp] with a sign-extended imm (64-bit
    /// when `w`).
    fn grp1_mi(&mut self, w: bool, ext: u8, base: Reg, disp: i32, imm: i32) {
        self.rex(w, 0, base, false);
        if Self::fits8(imm) {
            self.b(0x83);
            self.mem(ext, base, disp);
            self.b(imm as i8 as u8);
        } else {
            self.b(0x81);
            self.mem(ext, base, disp);
            self.d32(imm);
        }
    }
    pub fn add_ri(&mut self, r: Reg, imm: i32) {
        self.grp1_ri(0, r, imm);
    }
    pub fn sub_ri(&mut self, r: Reg, imm: i32) {
        self.grp1_ri(5, r, imm);
    }
    pub fn and_ri(&mut self, r: Reg, imm: i32) {
        self.grp1_ri(4, r, imm);
    }
    pub fn cmp_ri(&mut self, r: Reg, imm: i32) {
        self.grp1_ri(7, r, imm);
    }
    /// Flags of `r & imm` (ZF and SF of the 64-bit result are only used
    /// for ZF here: a mask within the low byte tests the low byte).
    pub fn test_ri(&mut self, r: Reg, imm: i32) {
        if (0..=0xff).contains(&imm) {
            // test r8, imm8 (REX for spl/bpl/sil/dil)
            self.rex(false, 0, r, (4..8).contains(&r));
            self.b(0xf6);
            self.rr(0, r);
            self.b(imm as u8);
            return;
        }
        self.rex(true, 0, r, false);
        self.b(0xf7);
        self.rr(0, r);
        self.d32(imm);
    }
    /// cmp qword [base + disp], sign-extended imm
    pub fn cmp_mi(&mut self, base: Reg, disp: i32, imm: i32) {
        self.grp1_mi(true, 7, base, disp, imm);
    }
    /// cmp r, qword [base + disp]
    pub fn cmp_rm(&mut self, r: Reg, base: Reg, disp: i32) {
        self.rex(true, r, base, false);
        self.b(0x3b);
        self.mem(r, base, disp);
    }
    /// test dword [base + disp], imm
    pub fn test32_mi(&mut self, base: Reg, disp: i32, imm: u32) {
        // a mask within one byte: test byte [base + disp + k], imm8 (ZF only)
        for k in 0..4u32 {
            if imm != 0 && imm & !(0xff << (8 * k)) == 0 {
                self.rex(false, 0, base, false);
                self.b(0xf6);
                self.mem(0, base, disp + k as i32);
                self.b((imm >> (8 * k)) as u8);
                return;
            }
        }
        self.rex(false, 0, base, false);
        self.b(0xf7);
        self.mem(0, base, disp);
        self.d32(imm as i32);
    }
    pub fn sar_ri(&mut self, r: Reg, n: u8) {
        self.rex(true, 0, r, false);
        self.b(0xc1);
        self.rr(7, r);
        self.b(n);
    }
    pub fn cmov(&mut self, cc: Cc, dst: Reg, src: Reg) {
        self.rex(true, dst, src, false);
        self.b(0x0f);
        self.b(0x40 | cc as u8);
        self.rr(dst, src);
    }
    pub fn jcc(&mut self, cc: Cc, l: Label) {
        self.jumps.push((self.buf.len() as u32, cc as u8));
        self.b(0x0f);
        self.b(0x80 | cc as u8);
        self.fix.push((self.buf.len() as u32, l));
        self.d32(0);
    }
    pub fn jmp(&mut self, l: Label) {
        self.jumps.push((self.buf.len() as u32, JMP_ALWAYS));
        self.b(0xe9);
        self.fix.push((self.buf.len() as u32, l));
        self.d32(0);
    }
    pub fn call_r(&mut self, r: Reg) {
        self.rex(false, 0, r, false);
        self.b(0xff);
        self.rr(2, r);
    }
    pub fn push(&mut self, r: Reg) {
        self.rex(false, 0, r, false);
        self.b(0x50 + (r & 7));
    }
    pub fn pop(&mut self, r: Reg) {
        self.rex(false, 0, r, false);
        self.b(0x58 + (r & 7));
    }
    pub fn ret(&mut self) {
        self.b(0xc3);
    }
    /// Code offset of a bound label.
    pub fn offset(&self, l: Label) -> usize {
        self.labels[l.0 as usize].expect("unbound label") as usize
    }
    /// call rel32 to a label
    pub fn call_l(&mut self, l: Label) {
        self.b(0xe8);
        self.fix.push((self.buf.len() as u32, l));
        self.d32(0);
    }
    pub fn jmp_r(&mut self, r: Reg) {
        self.rex(false, 0, r, false);
        self.b(0xff);
        self.rr(4, r);
    }
    /// byte [base + disp] = imm
    pub fn store8_i(&mut self, base: Reg, disp: i32, imm: u8) {
        self.rex(false, 0, base, false);
        self.b(0xc6);
        self.mem(0, base, disp);
        self.b(imm);
    }
    /// cmp byte [base + disp], imm
    pub fn cmp8_mi(&mut self, base: Reg, disp: i32, imm: u8) {
        self.rex(false, 0, base, false);
        self.b(0x80);
        self.mem(7, base, disp);
        self.b(imm);
    }
    /// cmp dword [base + disp], imm
    pub fn cmp32_mi(&mut self, base: Reg, disp: i32, imm: i32) {
        self.grp1_mi(false, 7, base, disp, imm);
    }
    /// dword [base + disp] = src
    pub fn store32(&mut self, base: Reg, disp: i32, src: Reg) {
        self.rex(false, src, base, false);
        self.b(0x89);
        self.mem(src, base, disp);
    }
    pub fn add32_ri(&mut self, r: Reg, imm: i32) {
        self.grp1_r32(0, r, imm);
    }
    pub fn cmp32_ri(&mut self, r: Reg, imm: i32) {
        self.grp1_r32(7, r, imm);
    }
    fn grp1_r32(&mut self, ext: u8, r: Reg, imm: i32) {
        self.rex(false, 0, r, false);
        if Self::fits8(imm) {
            self.b(0x83);
            self.rr(ext, r);
            self.b(imm as i8 as u8);
        } else {
            self.b(0x81);
            self.rr(ext, r);
            self.d32(imm);
        }
    }
    pub fn shr_ri(&mut self, r: Reg, n: u8) {
        self.rex(true, 0, r, false);
        self.b(0xc1);
        self.rr(5, r);
        self.b(n);
    }
    pub fn shl_ri(&mut self, r: Reg, n: u8) {
        self.rex(true, 0, r, false);
        self.b(0xc1);
        self.rr(4, r);
        self.b(n);
    }
    pub fn or_rr(&mut self, dst: Reg, src: Reg) {
        self.op_rr(0x09, src, dst);
    }
    pub fn xor_rr(&mut self, dst: Reg, src: Reg) {
        self.op_rr(0x31, src, dst);
    }
    /// r <<= cl
    pub fn shl_cl(&mut self, r: Reg) {
        self.rex(true, 0, r, false);
        self.b(0xd3);
        self.rr(4, r);
    }
    pub fn rol_ri(&mut self, r: Reg, n: u8) {
        self.rex(true, 0, r, false);
        self.b(0xc1);
        self.rr(0, r);
        self.b(n);
    }
    pub fn ror_ri(&mut self, r: Reg, n: u8) {
        self.rex(true, 0, r, false);
        self.b(0xc1);
        self.rr(1, r);
        self.b(n);
    }
    /// movq xmm, r64
    pub fn movq_xr(&mut self, x: u8, r: Reg) {
        self.b(0x66);
        self.rex(true, x, r, false);
        self.b(0x0f);
        self.b(0x6e);
        self.rr(x, r);
    }
    /// movq r64, xmm
    pub fn movq_rx(&mut self, r: Reg, x: u8) {
        self.b(0x66);
        self.rex(true, x, r, false);
        self.b(0x0f);
        self.b(0x7e);
        self.rr(x, r);
    }
    /// cvtsi2sd xmm, r64
    pub fn cvtsi2sd(&mut self, x: u8, r: Reg) {
        self.b(0xf2);
        self.rex(true, x, r, false);
        self.b(0x0f);
        self.b(0x2a);
        self.rr(x, r);
    }
    /// Scalar double op `dst op= src`: 0x58 add, 0x59 mul, 0x5c sub, 0x5e div.
    pub fn sd_op(&mut self, op: u8, dst: u8, src: u8) {
        self.b(0xf2);
        self.rex(false, dst, src, false);
        self.b(0x0f);
        self.b(op);
        self.rr(dst, src);
    }
    /// ucomisd a, b (flags as for an unsigned compare of a with b)
    pub fn ucomisd(&mut self, a: u8, b: u8) {
        self.b(0x66);
        self.rex(false, a, b, false);
        self.b(0x0f);
        self.b(0x2e);
        self.rr(a, b);
    }
    /// rdx:rax = sign extension of rax
    pub fn cqo(&mut self) {
        self.b(0x48);
        self.b(0x99);
    }
    /// signed rdx:rax / r -> rax quotient, rdx remainder
    pub fn idiv_r(&mut self, r: Reg) {
        self.rex(true, 0, r, false);
        self.b(0xf7);
        self.rr(7, r);
    }
    /// r >>= cl (arithmetic)
    pub fn sar_cl(&mut self, r: Reg) {
        self.rex(true, 0, r, false);
        self.b(0xd3);
        self.rr(7, r);
    }
    /// or qword [base + disp], src
    pub fn or_mr(&mut self, base: Reg, disp: i32, src: Reg) {
        self.rex(true, src, base, false);
        self.b(0x09);
        self.mem(src, base, disp);
    }
    /// add qword [base + disp], sign-extended imm
    pub fn add_mi(&mut self, base: Reg, disp: i32, imm: i32) {
        self.grp1_mi(true, 0, base, disp, imm);
    }
    /// rep stosq: rcx qwords of rax to [rdi..] (direction flag clear: ABI)
    pub fn rep_stosq(&mut self) {
        self.b(0xf3);
        self.b(0x48);
        self.b(0xab);
    }
    /// call qword [base + disp]
    pub fn call_m(&mut self, base: Reg, disp: i32) {
        self.rex(false, 0, base, false);
        self.b(0xff);
        self.mem(2, base, disp);
    }
}
