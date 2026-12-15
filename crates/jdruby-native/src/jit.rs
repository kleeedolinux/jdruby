//! Private MCJIT engine for native thunks and for LLVM modules loaded from
//! C (clang), bitcode or textual IR.
use inkwell::context::Context;
use inkwell::execution_engine::ExecutionEngine;
use inkwell::memory_buffer::MemoryBuffer;
use inkwell::module::Module;
use inkwell::passes::PassBuilderOptions;
use inkwell::targets::{CodeModel, InitializationConfig, RelocMode, Target, TargetMachine};
use inkwell::OptimizationLevel;

extern "C" {
    fn LLVMLoadLibraryPermanently(filename: *const std::ffi::c_char) -> i32;
    fn LLVMGetGlobalValueAddress(ee: *mut std::ffi::c_void, name: *const std::ffi::c_char) -> u64;
}

pub struct Jit {
    ctx: &'static Context,
    ee: Option<ExecutionEngine<'static>>,
    tm: TargetMachine,
    pub n: usize,
    /// Symbols defined by each loaded user module.
    pub modules: Vec<Vec<String>>,
}

impl Jit {
    pub fn new() -> Result<Jit, String> {
        Target::initialize_native(&InitializationConfig::default())?;
        unsafe { LLVMLoadLibraryPermanently(std::ptr::null()) };
        // C++ modules (Native.compile_cpp) need the C++ runtime; the jdruby binary itself
        // is not guaranteed to link libstdc++ (it depends on how LLVM was linked), so make
        // its symbols resolvable explicitly. Failure is harmless (C-only modules).
        #[cfg(target_os = "linux")]
        unsafe {
            LLVMLoadLibraryPermanently(c"libstdc++.so.6".as_ptr());
        }
        let ctx: &'static Context = Box::leak(Box::new(Context::create()));
        let triple = TargetMachine::get_default_triple();
        let t = Target::from_triple(&triple).map_err(|e| e.to_string())?;
        let cpu = TargetMachine::get_host_cpu_name().to_string();
        let feat = TargetMachine::get_host_cpu_features().to_string();
        let tm = t
            .create_target_machine(&triple, &cpu, &feat, OptimizationLevel::Default, RelocMode::Default, CodeModel::Default)
            .ok_or("cannot create target machine")?;
        Ok(Jit { ctx, ee: None, tm, n: 0, modules: vec![] })
    }

    fn parse(&self, bytes: &[u8], name: &str) -> Result<Module<'static>, String> {
        let buf = MemoryBuffer::create_from_memory_range_copy(bytes, name);
        let m = self.ctx.create_module_from_ir(buf).map_err(|e| format!("LLVM: {}", e.to_string().trim()))?;
        m.set_triple(&self.tm.get_triple());
        m.set_data_layout(&self.tm.get_target_data().get_data_layout());
        m.verify().map_err(|e| format!("LLVM verify: {}", e.to_string().trim()))?;
        Ok(m)
    }

    fn add(&mut self, m: Module<'static>, opt: bool) -> Result<(), String> {
        if opt {
            m.run_passes("default<O2>", &self.tm, PassBuilderOptions::create()).map_err(|e| e.to_string())?;
        }
        let m: &'static Module<'static> = Box::leak(Box::new(m));
        match &self.ee {
            Some(ee) => ee.add_module(m).map_err(|_| "add_module failed".to_string()),
            None => {
                let ee = m.create_jit_execution_engine(OptimizationLevel::Default).map_err(|e| e.to_string())?;
                self.ee = Some(ee);
                Ok(())
            }
        }
    }

    pub fn addr(&self, name: &str) -> Option<usize> {
        let ee = self.ee.as_ref()?;
        if let Ok(a) = ee.get_function_address(name) {
            if a != 0 {
                return Some(a);
            }
        }
        let c = std::ffi::CString::new(name).ok()?;
        let a = unsafe { LLVMGetGlobalValueAddress(ee.as_mut_ptr() as *mut std::ffi::c_void, c.as_ptr()) };
        (a != 0).then_some(a as usize)
    }

    /// Compiles textual IR defining the functions in `names`; returns their addresses.
    pub fn compile(&mut self, ir: &str, names: &[String]) -> Result<Vec<usize>, String> {
        let m = self.parse(ir.as_bytes(), "jdruby-native-thunk").map_err(|e| format!("{e}\n{ir}"))?;
        self.add(m, false)?;
        names.iter().map(|n| self.addr(n).ok_or_else(|| format!("JIT: {n} not found"))).collect()
    }

    /// Loads an LLVM module (bitcode or textual IR); returns its module id.
    pub fn load(&mut self, bytes: &[u8], name: &str) -> Result<usize, String> {
        let m = self.parse(bytes, name)?;
        let mut syms = vec![];
        let mut f = m.get_first_function();
        while let Some(fv) = f {
            if fv.count_basic_blocks() > 0 {
                syms.push(fv.get_name().to_string_lossy().into_owned());
            }
            f = fv.get_next_function();
        }
        let mut g = m.get_first_global();
        while let Some(gv) = g {
            if gv.get_initializer().is_some() && !gv.get_name().to_bytes().starts_with(b".") {
                syms.push(gv.get_name().to_string_lossy().into_owned());
            }
            g = gv.get_next_global();
        }
        self.add(m, true)?;
        self.modules.push(syms);
        Ok(self.modules.len() - 1)
    }
}

/// Makes a shared library's symbols visible to JIT-compiled modules.
pub fn expose_library(path: &str) {
    if let Ok(c) = std::ffi::CString::new(path) {
        unsafe { LLVMLoadLibraryPermanently(c.as_ptr()) };
    }
}
