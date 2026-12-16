//! Lazy libLLVM: the binary does not link libLLVM (`llvm-sys` feature
//! `no-llvm-linking`); every LLVM C-API function it calls is a stub defined
//! here that jumps through a slot. The first call of any stub `dlopen`s
//! libLLVM and fills all slots (`jd_llvm_load`).
//!
//! Why: linking libLLVM.so as DT_NEEDED costs every process ~38 MB of RSS at
//! load (33 MB of its text faulted in by static constructors + 5 MB of
//! relocated data), measured with /proc/<pid>/smaps on `jdruby -e 1`
//! (60 MB -> see the cg15 report). A process that never compiles now never
//! maps libLLVM.
//!
//! Adding a new LLVM C-API call: the link fails with `undefined reference to
//! LLVMxxx`; add the name to the list at the bottom.
//! `JDRUBY_LLVM_LIB=/path/libLLVM.so` overrides the library searched.

use std::ffi::{c_char, c_int, c_void, CStr, CString};

extern "C" {
    fn dlopen(file: *const c_char, mode: c_int) -> *mut c_void;
    fn dlsym(h: *mut c_void, name: *const c_char) -> *mut c_void;
    fn dlerror() -> *const c_char;
    static jd_llvm_tab_start: [usize; 0];
    static jd_llvm_tab_end: [usize; 0];
}

// RTLD_GLOBAL: JIT-compiled native code (jdruby-native, tests/native
// 05_llvm.rb) resolves libstdc++/libc symbols through the process scope,
// as it did when libLLVM (and so libstdc++) was DT_NEEDED.
const RTLD_NOW: c_int = 2 | 0x100;

static ONCE: std::sync::Once = std::sync::Once::new();
static LOADED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether libLLVM has been loaded in this process.
pub fn loaded() -> bool {
    LOADED.load(std::sync::atomic::Ordering::Acquire)
}

fn candidates() -> Vec<String> {
    let mut v = vec![];
    if let Ok(p) = std::env::var("JDRUBY_LLVM_LIB") {
        v.push(p);
    }
    if let Some(p) = option_env!("LLVM_SYS_181_PREFIX") {
        v.push(format!("{p}/lib/libLLVM.so.18.1"));
        v.push(format!("{p}/lib/libLLVM.so"));
    }
    v.extend(["libLLVM.so.18.1", "libLLVM-18.so", "/usr/lib/llvm-18/lib/libLLVM.so.18.1"].map(String::from));
    v
}

/// Loads libLLVM and binds every stub (idempotent, thread-safe).
#[no_mangle]
pub extern "C" fn jd_llvm_load() {
    ONCE.call_once(|| unsafe {
        let mut h = std::ptr::null_mut();
        let mut errs = String::new();
        for c in candidates() {
            let cs = CString::new(c.clone()).unwrap();
            h = dlopen(cs.as_ptr(), RTLD_NOW);
            if !h.is_null() {
                break;
            }
            let e = dlerror();
            if !e.is_null() {
                errs.push_str(&format!("\n  {}", CStr::from_ptr(e).to_string_lossy()));
            }
        }
        if h.is_null() {
            eprintln!("jdruby: cannot load libLLVM (set JDRUBY_LLVM_LIB):{errs}");
            std::process::abort();
        }
        let mut p = jd_llvm_tab_start.as_ptr();
        let end = jd_llvm_tab_end.as_ptr();
        while p < end {
            let name = *p as *const c_char;
            let slot = *p.add(1) as *mut usize;
            // dlsym on the handle: RTLD_DEFAULT would find our own stub
            let f = dlsym(h, name);
            if f.is_null() {
                eprintln!("jdruby: libLLVM lacks {}", CStr::from_ptr(name).to_string_lossy());
                std::process::abort();
            }
            std::ptr::write_volatile(slot, f as usize);
            p = p.add(2);
        }
        LOADED.store(true, std::sync::atomic::Ordering::Release);
    });
}

/// Drops libLLVM's text pages from RSS (`madvise(MADV_DONTNEED)` on its
/// `r-xp` mappings: clean file pages, they fault back in from the page cache
/// on the next compile). Writable/relocated mappings are left alone. Returns
/// the bytes advised. Call when the compiler goes idle.
pub fn trim() -> usize {
    extern "C" {
        fn madvise(a: *mut c_void, len: usize, advice: c_int) -> c_int;
    }
    if !loaded() || std::env::var("JDRUBY_LLVM_TRIM").as_deref() == Ok("0") {
        return 0;
    }
    let Ok(maps) = std::fs::read_to_string("/proc/self/maps") else { return 0 };
    let mut n = 0;
    for l in maps.lines() {
        let mut w = l.split_whitespace();
        let (Some(r), Some(perm)) = (w.next(), w.next()) else { continue };
        if perm != "r-xp" || !l.contains("libLLVM") {
            continue;
        }
        let Some((a, b)) = r.split_once('-') else { continue };
        let (Ok(a), Ok(b)) = (usize::from_str_radix(a, 16), usize::from_str_radix(b, 16)) else { continue };
        if unsafe { madvise(a as *mut c_void, b - a, 4) } == 0 {
            n += b - a;
        }
    }
    n
}

// Slow path shared by all stubs: %r11 = address of the stub's slot. Saves
// the integer and vector argument registers (and %al for varargs) around
// the load, then tail-jumps to the bound function.
std::arch::global_asm!(
    ".text",
    ".p2align 4",
    "jd_llvm_slow:",
    "pushq %rdi", "pushq %rsi", "pushq %rdx", "pushq %rcx",
    "pushq %r8", "pushq %r9", "pushq %rax", "pushq %r11",
    "subq $136, %rsp",
    "movdqu %xmm0, 0(%rsp)", "movdqu %xmm1, 16(%rsp)", "movdqu %xmm2, 32(%rsp)", "movdqu %xmm3, 48(%rsp)",
    "movdqu %xmm4, 64(%rsp)", "movdqu %xmm5, 80(%rsp)", "movdqu %xmm6, 96(%rsp)", "movdqu %xmm7, 112(%rsp)",
    "call jd_llvm_load",
    "movdqu 0(%rsp), %xmm0", "movdqu 16(%rsp), %xmm1", "movdqu 32(%rsp), %xmm2", "movdqu 48(%rsp), %xmm3",
    "movdqu 64(%rsp), %xmm4", "movdqu 80(%rsp), %xmm5", "movdqu 96(%rsp), %xmm6", "movdqu 112(%rsp), %xmm7",
    "addq $136, %rsp",
    "popq %r11", "popq %rax", "popq %r9", "popq %r8",
    "popq %rcx", "popq %rdx", "popq %rsi", "popq %rdi",
    "jmpq *(%r11)",
    options(att_syntax)
);

macro_rules! stubs {
    ($($n:ident)*) => {
        std::arch::global_asm!(
            ".pushsection .data.rel.ro.jd_llvm_tab,\"aw\"",
            ".p2align 3",
            ".globl jd_llvm_tab_start",
            ".hidden jd_llvm_tab_start",
            "jd_llvm_tab_start:",
            $(concat!(".quad jd_name_", stringify!($n), ", jd_slot_", stringify!($n)),)*
            ".globl jd_llvm_tab_end",
            ".hidden jd_llvm_tab_end",
            "jd_llvm_tab_end:",
            ".popsection",
            ".pushsection .bss.jd_llvm_slots,\"aw\",@nobits",
            ".p2align 3",
            $(concat!("jd_slot_", stringify!($n), ": .zero 8"),)*
            ".popsection",
            ".pushsection .rodata.jd_llvm_names,\"a\"",
            $(concat!("jd_name_", stringify!($n), ": .asciz \"", stringify!($n), "\""),)*
            ".popsection",
            ".text",
            $(
                concat!(".globl ", stringify!($n)),
                concat!(".type ", stringify!($n), ",@function"),
                ".p2align 4",
                concat!(stringify!($n), ":"),
                concat!("movq jd_slot_", stringify!($n), "(%rip), %r10"),
                "testq %r10, %r10",
                concat!("jz jd_slow_", stringify!($n)),
                "jmpq *%r10",
                concat!("jd_slow_", stringify!($n), ":"),
                concat!("leaq jd_slot_", stringify!($n), "(%rip), %r11"),
                "jmp jd_llvm_slow",
            )*
            options(att_syntax)
        );
    };
}

stubs! {
    LLVMIsPoison LLVMAddGlobalMapping LLVMAddModule LLVMContextCreate LLVMContextDispose LLVMCopyStringRepOfTargetData
    LLVMCountBasicBlocks LLVMCreateJITCompilerForModule LLVMCreateMemoryBufferWithMemoryRangeCopy LLVMCreateMessage
    LLVMCreatePassBuilderOptions LLVMCreateTargetDataLayout LLVMCreateTargetMachine LLVMDisposeExecutionEngine
    LLVMDisposeMessage LLVMDisposeModule LLVMDisposePassBuilderOptions LLVMDisposeTargetData LLVMDisposeTargetMachine
    LLVMGetDataLayoutStr LLVMGetDefaultTargetTriple LLVMGetErrorMessage LLVMGetExecutionEngineTargetData
    LLVMGetFirstFunction LLVMGetFirstGlobal LLVMGetFirstUse LLVMGetFunctionAddress LLVMGetGlobalValueAddress
    LLVMGetHostCPUFeatures LLVMGetHostCPUName LLVMGetInitializer LLVMGetNamedFunction LLVMGetNextFunction
    LLVMGetNextGlobal LLVMGetTargetFromTriple LLVMGetTargetMachineTriple LLVMGetTypeKind LLVMGetValueKind
    LLVMGetValueName2 LLVMGlobalGetValueType
    LLVMInitializeAArch64AsmParser LLVMInitializeAArch64AsmPrinter LLVMInitializeAArch64Disassembler
    LLVMInitializeAArch64Target LLVMInitializeAArch64TargetInfo LLVMInitializeAArch64TargetMC
    LLVMInitializeAMDGPUAsmParser LLVMInitializeAMDGPUAsmPrinter LLVMInitializeAMDGPUDisassembler
    LLVMInitializeAMDGPUTarget LLVMInitializeAMDGPUTargetInfo LLVMInitializeAMDGPUTargetMC
    LLVMInitializeARMAsmParser LLVMInitializeARMAsmPrinter LLVMInitializeARMDisassembler
    LLVMInitializeARMTarget LLVMInitializeARMTargetInfo LLVMInitializeARMTargetMC
    LLVMInitializeAVRAsmParser LLVMInitializeAVRAsmPrinter LLVMInitializeAVRDisassembler
    LLVMInitializeAVRTarget LLVMInitializeAVRTargetInfo LLVMInitializeAVRTargetMC
    LLVMInitializeBPFAsmParser LLVMInitializeBPFAsmPrinter LLVMInitializeBPFDisassembler
    LLVMInitializeBPFTarget LLVMInitializeBPFTargetInfo LLVMInitializeBPFTargetMC
    LLVMInitializeHexagonAsmParser LLVMInitializeHexagonAsmPrinter LLVMInitializeHexagonDisassembler
    LLVMInitializeHexagonTarget LLVMInitializeHexagonTargetInfo LLVMInitializeHexagonTargetMC
    LLVMInitializeLanaiAsmParser LLVMInitializeLanaiAsmPrinter LLVMInitializeLanaiDisassembler
    LLVMInitializeLanaiTarget LLVMInitializeLanaiTargetInfo LLVMInitializeLanaiTargetMC
    LLVMInitializeLoongArchAsmParser LLVMInitializeLoongArchAsmPrinter LLVMInitializeLoongArchDisassembler
    LLVMInitializeLoongArchTarget LLVMInitializeLoongArchTargetInfo LLVMInitializeLoongArchTargetMC
    LLVMInitializeM68kAsmParser LLVMInitializeM68kAsmPrinter LLVMInitializeM68kDisassembler
    LLVMInitializeM68kTarget LLVMInitializeM68kTargetInfo LLVMInitializeM68kTargetMC
    LLVMInitializeMSP430AsmParser LLVMInitializeMSP430AsmPrinter LLVMInitializeMSP430Disassembler
    LLVMInitializeMSP430Target LLVMInitializeMSP430TargetInfo LLVMInitializeMSP430TargetMC
    LLVMInitializeMipsAsmParser LLVMInitializeMipsAsmPrinter LLVMInitializeMipsDisassembler
    LLVMInitializeMipsTarget LLVMInitializeMipsTargetInfo LLVMInitializeMipsTargetMC
    LLVMInitializeNVPTXAsmPrinter LLVMInitializeNVPTXTarget LLVMInitializeNVPTXTargetInfo LLVMInitializeNVPTXTargetMC
    LLVMInitializePowerPCAsmParser LLVMInitializePowerPCAsmPrinter LLVMInitializePowerPCDisassembler
    LLVMInitializePowerPCTarget LLVMInitializePowerPCTargetInfo LLVMInitializePowerPCTargetMC
    LLVMInitializeRISCVAsmParser LLVMInitializeRISCVAsmPrinter LLVMInitializeRISCVDisassembler
    LLVMInitializeRISCVTarget LLVMInitializeRISCVTargetInfo LLVMInitializeRISCVTargetMC
    LLVMInitializeSparcAsmParser LLVMInitializeSparcAsmPrinter LLVMInitializeSparcDisassembler
    LLVMInitializeSparcTarget LLVMInitializeSparcTargetInfo LLVMInitializeSparcTargetMC
    LLVMInitializeSystemZAsmParser LLVMInitializeSystemZAsmPrinter LLVMInitializeSystemZDisassembler
    LLVMInitializeSystemZTarget LLVMInitializeSystemZTargetInfo LLVMInitializeSystemZTargetMC
    LLVMInitializeVEAsmParser LLVMInitializeVEAsmPrinter LLVMInitializeVEDisassembler
    LLVMInitializeVETarget LLVMInitializeVETargetInfo LLVMInitializeVETargetMC
    LLVMInitializeWebAssemblyAsmParser LLVMInitializeWebAssemblyAsmPrinter LLVMInitializeWebAssemblyDisassembler
    LLVMInitializeWebAssemblyTarget LLVMInitializeWebAssemblyTargetInfo LLVMInitializeWebAssemblyTargetMC
    LLVMInitializeX86AsmParser LLVMInitializeX86AsmPrinter LLVMInitializeX86Disassembler
    LLVMInitializeX86Target LLVMInitializeX86TargetInfo LLVMInitializeX86TargetMC
    LLVMInitializeXCoreAsmPrinter LLVMInitializeXCoreDisassembler LLVMInitializeXCoreTarget
    LLVMInitializeXCoreTargetInfo LLVMInitializeXCoreTargetMC
    LLVMInitializeXtensaAsmParser LLVMInitializeXtensaDisassembler LLVMInitializeXtensaTarget
    LLVMInitializeXtensaTargetInfo LLVMInitializeXtensaTargetMC
    LLVMIsAFunction LLVMIsAInstruction LLVMIsConstant LLVMIsNull LLVMLinkInMCJIT LLVMLoadLibraryPermanently
    LLVMParseCommandLineOptions LLVMParseIRInContext LLVMPrintModuleToString LLVMPrintTypeToString
    LLVMPrintValueToString LLVMRemoveModule LLVMRunPasses LLVMSetDataLayout LLVMSetTarget LLVMTargetMachineEmitToFile LLVMTypeOf
    LLVMVerifyModule
    LLVMTargetMachineEmitToMemoryBuffer LLVMGetBufferStart LLVMGetBufferSize LLVMDisposeMemoryBuffer
    LLVMModuleCreateWithNameInContext LLVMGetExecutionEngineTargetMachine
}
