//! zeroc-llvm — LLVM IR backend for the Zero language.
//!
//! Emits textual LLVM IR (opaque pointers, LLVM 15+) that is compiled with
//! `clang` together with the embedded C runtime (`runtime.c`).
//!
//! # Supported subset
//!
//! Values, variables (mutable / `<const>`), functions (calm and typed
//! parameters / return checks), operators, `if`/`else_if`/`else`, `while`,
//! `for` (ranges + steps), `each` (int + string), `switch`, `break` /
//! `continue`, `return`, `type_to<T>`, `call_sys`, `io.print` / `input` /
//! `input_s`, and the zero-level math / strings / sys / sleep helpers.
//!
//! Features that need the Rust backend (`call_rust`, `scope lowlevel`, raw
//! Rust std headers with unknown functions, `win`, `network`, `server`,
//! `try` / `catch`, io streams) return [`Unsupported`] so the driver can
//! fall back to `zeroc-codegen`.

use std::collections::HashMap;
use std::fmt::Write as _;
use zeroc_ast::{BinOp, Block, Expr, Function, Item, Program, ScopeKind, Stmt, UnOp, ZType};
use zeroc_import::Loader;

/// C runtime source compiled together with every generated LLVM module.
pub const RUNTIME_C: &str = include_str!("runtime.c");

/// A generated LLVM IR module (textual `.ll`).
#[derive(Debug, Clone)]
pub struct Module {
    pub ir: String,
}

/// The program uses a construct the LLVM backend does not support yet.
/// The driver should fall back to the Rust backend.
#[derive(Debug, Clone)]
pub struct Unsupported(pub String);

impl std::fmt::Display for Unsupported {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl std::error::Error for Unsupported {}

/// Runtime functions from `runtime.c` with their arities (same names as the
/// Zero low-level std functions, pointer-based ZVal ABI).
const RUNTIME_FNS: &[(&str, usize)] = &[
    // math (lowlevel_math)
    ("zadd", 2),
    ("zsub", 2),
    ("zmul", 2),
    ("zdiv", 2),
    ("zrem", 2),
    ("zneg", 1),
    ("zsqrt", 1),
    ("zfloor", 1),
    ("zceil", 1),
    ("zround", 1),
    ("zabs", 1),
    ("zsign", 1),
    ("zmax", 2),
    ("zmin", 2),
    ("zclamp", 3),
    ("zpow", 2),
    ("zfactorial", 1),
    ("zgcd", 2),
    ("zlcm", 2),
    ("zis_even", 1),
    ("zis_odd", 1),
    ("zdigit_sum", 1),
    // strings (lowlevel_strings)
    ("zlen", 1),
    ("zupper", 1),
    ("zlower", 1),
    ("ztrim", 1),
    ("zcontains", 2),
    ("zstartswith", 2),
    ("zendswith", 2),
    ("zis_empty", 1),
    ("zchar_at", 2),
    ("zsubstr", 3),
    ("zreplace", 3),
    ("zrepeat", 2),
    ("zreverse", 1),
    ("zindex_of", 2),
    ("zcount", 2),
    // sys (lowlevel_sys)
    ("zpath_join", 2),
    ("zformat_path", 1),
    ("zuser_path", 0),
    ("ztaskkill", 1),
    // sleep (lowlevel_sleep)
    ("zsleep", 1),
];

/// All runtime declarations emitted at the top of every module.
const RUNTIME_DECLS: &str = "\
declare ptr @zero_nil()
declare ptr @zero_int(i64)
declare ptr @zero_float(double)
declare ptr @zero_bool(i32)
declare ptr @zero_str(ptr, i64)
declare i32 @zero_truthy(ptr)
declare i32 @zero_tag(ptr)
declare i64 @zero_as_int(ptr)
declare i64 @zero_as_int_or(ptr, i64)
declare ptr @zero_add(ptr, ptr)
declare ptr @zero_sub(ptr, ptr)
declare ptr @zero_mul(ptr, ptr)
declare ptr @zero_div(ptr, ptr)
declare ptr @zero_rem(ptr, ptr)
declare ptr @zero_neg(ptr)
declare ptr @zero_not(ptr)
declare ptr @zero_eq(ptr, ptr)
declare ptr @zero_ne(ptr, ptr)
declare ptr @zero_lt(ptr, ptr)
declare ptr @zero_le(ptr, ptr)
declare ptr @zero_gt(ptr, ptr)
declare ptr @zero_ge(ptr, ptr)
declare ptr @zero_to_int(ptr)
declare ptr @zero_to_float(ptr)
declare ptr @zero_to_str(ptr)
declare ptr @zero_to_bool(ptr)
declare void @zero_check_type(ptr, i32)
declare void @zero_print_fmt(ptr, i64, ptr, i64)
declare void @zero_print_dyn(ptr, ptr, i64)
declare ptr @zero_input_s()
declare ptr @zero_input_fmt(ptr, i64, ptr, i64)
declare ptr @zero_input_dyn(ptr, ptr, i64)
declare ptr @zero_call_sys(ptr)
declare i64 @zero_str_char_count(ptr)
declare ptr @zero_str_char_at(ptr, i64)
declare ptr @zadd(ptr, ptr)
declare ptr @zsub(ptr, ptr)
declare ptr @zmul(ptr, ptr)
declare ptr @zdiv(ptr, ptr)
declare ptr @zrem(ptr, ptr)
declare ptr @zneg(ptr)
declare ptr @zsqrt(ptr)
declare ptr @zfloor(ptr)
declare ptr @zceil(ptr)
declare ptr @zround(ptr)
declare ptr @zabs(ptr)
declare ptr @zsign(ptr)
declare ptr @zmax(ptr, ptr)
declare ptr @zmin(ptr, ptr)
declare ptr @zclamp(ptr, ptr, ptr)
declare ptr @zpow(ptr, ptr)
declare ptr @zfactorial(ptr)
declare ptr @zgcd(ptr, ptr)
declare ptr @zlcm(ptr, ptr)
declare ptr @zis_even(ptr)
declare ptr @zis_odd(ptr)
declare ptr @zdigit_sum(ptr)
declare ptr @zlen(ptr)
declare ptr @zupper(ptr)
declare ptr @zlower(ptr)
declare ptr @ztrim(ptr)
declare ptr @zcontains(ptr, ptr)
declare ptr @zstartswith(ptr, ptr)
declare ptr @zendswith(ptr, ptr)
declare ptr @zis_empty(ptr)
declare ptr @zchar_at(ptr, ptr)
declare ptr @zsubstr(ptr, ptr, ptr)
declare ptr @zreplace(ptr, ptr, ptr)
declare ptr @zrepeat(ptr, ptr)
declare ptr @zreverse(ptr)
declare ptr @zindex_of(ptr, ptr)
declare ptr @zcount(ptr, ptr)
declare ptr @zpath_join(ptr, ptr)
declare ptr @zformat_path(ptr)
declare ptr @zuser_path()
declare ptr @ztaskkill(ptr)
declare ptr @zsleep(ptr)
";

/// Generate an LLVM IR module for `prog` (plus all Zero header functions)
/// for the host target.
pub fn generate(prog: &Program, loader: &Loader) -> Result<Module, Unsupported> {
    generate_for(prog, loader, None)
}

/// Like [`generate`], but records `target` (an LLVM triple such as
/// `x86_64-unknown-linux-musl`) in the module.
pub fn generate_for(
    prog: &Program,
    loader: &Loader,
    target: Option<&str>,
) -> Result<Module, Unsupported> {
    if loader.win_imported {
        return Err(Unsupported("`win` (Slint) needs the Rust backend".into()));
    }
    if loader.net_imported {
        return Err(Unsupported("`network` needs the Rust backend".into()));
    }
    let mut g = Gen::new(loader);
    g.target = target.map(str::to_string);
    for f in prog.functions() {
        g.defs.insert(f.name.clone(), f.params.len());
    }
    for (_, hp) in &loader.zero_headers {
        for f in hp.functions() {
            g.defs.insert(f.name.clone(), f.params.len());
        }
    }
    for f in prog.functions() {
        g.gen_function(f)?;
    }
    for (_, hp) in &loader.zero_headers {
        for f in hp.functions() {
            g.gen_function(f)?;
        }
    }
    g.gen_entry(prog)?;
    Ok(Module { ir: g.finish() })
}

fn ty_code(ty: ZType) -> i32 {
    match ty {
        ZType::Int => 1,
        ZType::Float => 2,
        ZType::Str => 3,
        ZType::Bool => 4,
    }
}

/// Escape bytes for an LLVM `c"..."` string literal.
fn llvm_escape(bytes: &[u8]) -> String {
    let mut s = String::new();
    for &b in bytes {
        if (0x20..=0x7E).contains(&b) && b != b'"' && b != b'\\' {
            s.push(b as char);
        } else {
            let _ = write!(s, "\\{:02X}", b);
        }
    }
    s
}

struct LoopCtx {
    break_label: String,
    continue_label: String,
}

struct Gen<'a> {
    loader: &'a Loader,
    /// Zero function name -> parameter count.
    defs: HashMap<String, usize>,
    /// Finished function definitions.
    funcs: String,
    /// String constants: (name, bytes).
    globals: Vec<(String, Vec<u8>)>,
    tmp: usize,
    label_n: usize,
    // Current function state.
    allocas: String,
    body: String,
    terminated: bool,
    scopes: Vec<HashMap<String, String>>,
    loops: Vec<LoopCtx>,
    ret_ty: Option<ZType>,
    in_top_main: bool,
    /// Optional LLVM target triple recorded in the module.
    target: Option<String>,
}

impl<'a> Gen<'a> {
    fn new(loader: &'a Loader) -> Self {
        Gen {
            loader,
            defs: HashMap::new(),
            funcs: String::new(),
            globals: Vec::new(),
            tmp: 0,
            label_n: 0,
            allocas: String::new(),
            body: String::new(),
            terminated: false,
            scopes: Vec::new(),
            loops: Vec::new(),
            ret_ty: None,
            in_top_main: false,
            target: None,
        }
    }

    fn finish(self) -> String {
        let mut out = String::new();
        out.push_str("; Generated by Zero compiler (LLVM backend)\n");
        if let Some(target) = &self.target {
            let _ = writeln!(out, "target triple = \"{target}\"");
        }
        out.push('\n');
        for (name, bytes) in &self.globals {
            let _ = writeln!(
                out,
                "{} = private unnamed_addr constant [{} x i8] c\"{}\\00\"",
                name,
                bytes.len() + 1,
                llvm_escape(bytes)
            );
        }
        if !self.globals.is_empty() {
            out.push('\n');
        }
        out.push_str(RUNTIME_DECLS);
        out.push('\n');
        out.push_str(&self.funcs);
        out
    }

    // ---- low-level helpers ----

    fn tmp(&mut self) -> String {
        self.tmp += 1;
        format!("%t{}", self.tmp)
    }

    fn label(&mut self, prefix: &str) -> String {
        self.label_n += 1;
        format!("{}{}", prefix, self.label_n)
    }

    fn emit(&mut self, line: &str) {
        self.body.push_str("  ");
        self.body.push_str(line);
        self.body.push('\n');
    }

    fn start_block(&mut self, label: &str) {
        self.body.push_str(label);
        self.body.push_str(":\n");
        self.terminated = false;
    }

    fn begin_fn(&mut self) {
        self.allocas.clear();
        self.body.clear();
        self.terminated = false;
        self.scopes.clear();
        self.loops.clear();
        self.ret_ty = None;
        self.in_top_main = false;
        self.tmp = 0;
        self.label_n = 0;
    }

    fn end_fn(&mut self, header: &str) {
        self.funcs.push_str(header);
        self.funcs.push_str("\nentry:\n");
        self.funcs.push_str(&self.allocas);
        self.funcs.push_str(&self.body);
        self.funcs.push_str("}\n\n");
    }

    fn new_slot(&mut self) -> String {
        self.tmp += 1;
        let reg = format!("%v{}", self.tmp);
        let _ = writeln!(self.allocas, "  {} = alloca ptr", reg);
        reg
    }

    fn new_i64_slot(&mut self) -> String {
        self.tmp += 1;
        let reg = format!("%v{}", self.tmp);
        let _ = writeln!(self.allocas, "  {} = alloca i64", reg);
        reg
    }

    fn new_ptr_array(&mut self, n: usize) -> String {
        self.tmp += 1;
        let reg = format!("%v{}", self.tmp);
        let _ = writeln!(self.allocas, "  {} = alloca [{} x ptr]", reg, n);
        reg
    }

    fn lookup(&self, name: &str) -> Option<String> {
        for scope in self.scopes.iter().rev() {
            if let Some(slot) = scope.get(name) {
                return Some(slot.clone());
            }
        }
        None
    }

    fn declare_var(&mut self, name: &str) -> String {
        let slot = self.new_slot();
        self.scopes
            .last_mut()
            .expect("scope stack")
            .insert(name.to_string(), slot.clone());
        slot
    }

    fn str_const(&mut self, s: &str) -> String {
        if let Some((name, _)) = self
            .globals
            .iter()
            .find(|(_, b)| b.as_slice() == s.as_bytes())
        {
            return name.clone();
        }
        let name = format!("@.str{}", self.globals.len());
        self.globals.push((name.clone(), s.as_bytes().to_vec()));
        name
    }

    // ---- functions ----

    fn gen_function(&mut self, f: &Function) -> Result<(), Unsupported> {
        let Block::Stmts(stmts) = &f.body else {
            return Err(Unsupported(format!(
                "function '{}' has a raw lowlevel body",
                f.name
            )));
        };
        self.begin_fn();
        self.ret_ty = f.ret;
        self.scopes.push(HashMap::new());
        let mut params = Vec::new();
        for (i, p) in f.params.iter().enumerate() {
            params.push(format!("ptr %arg{i}"));
            let slot = self.declare_var(&p.name);
            self.emit(&format!("store ptr %arg{i}, ptr {slot}"));
        }
        for p in &f.params {
            if let Some(ty) = p.ty {
                let slot = self.lookup(&p.name).unwrap();
                let v = self.tmp();
                self.emit(&format!("{v} = load ptr, ptr {slot}"));
                self.emit(&format!(
                    "call void @zero_check_type(ptr {v}, i32 {})",
                    ty_code(ty)
                ));
            }
        }
        for s in stmts {
            self.gen_stmt(s)?;
        }
        if !self.terminated {
            let nil = self.tmp();
            self.emit(&format!("{nil} = call ptr @zero_nil()"));
            if let Some(ty) = self.ret_ty {
                self.emit(&format!(
                    "call void @zero_check_type(ptr {nil}, i32 {})",
                    ty_code(ty)
                ));
            }
            self.emit(&format!("ret ptr {nil}"));
        }
        self.scopes.pop();
        self.end_fn(&format!(
            "define ptr @zv_{}({}) {{",
            f.name,
            params.join(", ")
        ));
        Ok(())
    }

    fn gen_entry(&mut self, prog: &Program) -> Result<(), Unsupported> {
        let tops: Vec<&Stmt> = prog
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Top(s) => Some(s),
                _ => None,
            })
            .collect();
        if !tops.is_empty() {
            self.begin_fn();
            self.in_top_main = true;
            self.scopes.push(HashMap::new());
            for s in &tops {
                self.gen_stmt(s)?;
            }
            if !self.terminated {
                self.emit("ret i32 0");
            }
            self.scopes.pop();
            self.end_fn("define i32 @main() {");
            return Ok(());
        }
        match self.defs.get("main") {
            Some(0) => {
                self.begin_fn();
                let r = self.tmp();
                self.emit(&format!("{r} = call ptr @zv_main()"));
                self.emit("ret i32 0");
                self.end_fn("define i32 @main() {");
                Ok(())
            }
            Some(n) => Err(Unsupported(format!("`main` with {n} parameters"))),
            None => Err(Unsupported("no entry point found".into())),
        }
    }

    // ---- statements ----

    fn gen_block(&mut self, block: &Block) -> Result<(), Unsupported> {
        match block {
            Block::Raw(_) => Err(Unsupported("raw lowlevel block".into())),
            Block::Stmts(stmts) => {
                self.scopes.push(HashMap::new());
                let mut res = Ok(());
                for s in stmts {
                    if let Err(e) = self.gen_stmt(s) {
                        res = Err(e);
                        break;
                    }
                }
                self.scopes.pop();
                res
            }
        }
    }

    fn gen_stmt(&mut self, stmt: &Stmt) -> Result<(), Unsupported> {
        if self.terminated {
            return Ok(());
        }
        match stmt {
            Stmt::Assign { name, value, .. } => {
                let v = self.gen_expr(value)?;
                if let Some(slot) = self.lookup(name) {
                    self.emit(&format!("store ptr {v}, ptr {slot}"));
                } else {
                    let slot = self.declare_var(name);
                    self.emit(&format!("store ptr {v}, ptr {slot}"));
                }
            }
            Stmt::Expr(e) => {
                let _ = self.gen_expr(e)?;
            }
            Stmt::Return { value } => {
                let v = match value {
                    Some(e) => Some(self.gen_expr(e)?),
                    None => None,
                };
                if self.in_top_main {
                    self.emit("ret i32 0");
                } else {
                    let vr = match v {
                        Some(r) => r,
                        None => {
                            let t = self.tmp();
                            self.emit(&format!("{t} = call ptr @zero_nil()"));
                            t
                        }
                    };
                    if let Some(ty) = self.ret_ty {
                        self.emit(&format!(
                            "call void @zero_check_type(ptr {vr}, i32 {})",
                            ty_code(ty)
                        ));
                    }
                    self.emit(&format!("ret ptr {vr}"));
                }
                self.terminated = true;
            }
            Stmt::WinCreate { .. } => {
                return Err(Unsupported("window creation (`win`)".into()));
            }
            Stmt::Break { .. } => {
                let Some(ctx) = self.loops.last() else {
                    return Err(Unsupported("break outside loop".into()));
                };
                let lbl = ctx.break_label.clone();
                self.emit(&format!("br label %{lbl}"));
                self.terminated = true;
            }
            Stmt::Continue { .. } => {
                let Some(ctx) = self.loops.last() else {
                    return Err(Unsupported("continue outside loop".into()));
                };
                let lbl = ctx.continue_label.clone();
                self.emit(&format!("br label %{lbl}"));
                self.terminated = true;
            }
            Stmt::Scope { kind, block, .. } => match kind {
                ScopeKind::HighLevel => self.gen_block(block)?,
                ScopeKind::LowLevel => {
                    return Err(Unsupported("`scope lowlevel` raw Rust".into()));
                }
            },
            Stmt::If {
                cond,
                then,
                else_ifs,
                else_branch,
            } => self.gen_if(cond, then, else_ifs, else_branch)?,
            Stmt::While { cond, body } => self.gen_while(cond, body)?,
            Stmt::For {
                var,
                start,
                end,
                inclusive,
                step,
                body,
            } => self.gen_for(var, start, end, *inclusive, step, body)?,
            Stmt::Each { var, iter, body } => self.gen_each(var, iter, body)?,
            Stmt::Switch {
                value,
                arms,
                default,
            } => self.gen_switch(value, arms, default.as_ref())?,
            Stmt::Try { .. } => {
                return Err(Unsupported("`try` / `catch`".into()));
            }
        }
        Ok(())
    }

    fn truthy_of(&mut self, v: &str) -> String {
        let t = self.tmp();
        self.emit(&format!("{t} = call i32 @zero_truthy(ptr {v})"));
        let b = self.tmp();
        self.emit(&format!("{b} = icmp ne i32 {t}, 0"));
        b
    }

    fn cond_bool(&mut self, e: &Expr) -> Result<String, Unsupported> {
        let v = self.gen_expr(e)?;
        Ok(self.truthy_of(&v))
    }

    fn gen_if(
        &mut self,
        cond: &Expr,
        then: &Block,
        else_ifs: &[(Expr, Block)],
        else_branch: &Option<Block>,
    ) -> Result<(), Unsupported> {
        let end = self.label("ifend");
        let c = self.cond_bool(cond)?;
        let then_l = self.label("ifthen");
        let mut else_l = self.label("ifelse");
        self.emit(&format!("br i1 {c}, label %{then_l}, label %{else_l}"));
        self.start_block(&then_l);
        self.gen_block(then)?;
        if !self.terminated {
            self.emit(&format!("br label %{end}"));
        }
        for (ec, eb) in else_ifs {
            self.start_block(&else_l);
            let c2 = self.cond_bool(ec)?;
            let t2 = self.label("elif");
            let e2 = self.label("ifelse");
            self.emit(&format!("br i1 {c2}, label %{t2}, label %{e2}"));
            self.start_block(&t2);
            self.gen_block(eb)?;
            if !self.terminated {
                self.emit(&format!("br label %{end}"));
            }
            else_l = e2;
        }
        if let Some(eb) = else_branch {
            self.start_block(&else_l);
            self.gen_block(eb)?;
            if !self.terminated {
                self.emit(&format!("br label %{end}"));
            }
        } else {
            self.start_block(&else_l);
            self.emit(&format!("br label %{end}"));
        }
        self.start_block(&end);
        Ok(())
    }

    fn gen_while(&mut self, cond: &Expr, body: &Block) -> Result<(), Unsupported> {
        let cond_l = self.label("wcond");
        let body_l = self.label("wbody");
        let end_l = self.label("wend");
        self.emit(&format!("br label %{cond_l}"));
        self.start_block(&cond_l);
        let c = self.cond_bool(cond)?;
        self.emit(&format!("br i1 {c}, label %{body_l}, label %{end_l}"));
        self.start_block(&body_l);
        self.loops.push(LoopCtx {
            break_label: end_l.clone(),
            continue_label: cond_l.clone(),
        });
        self.gen_block(body)?;
        self.loops.pop();
        if !self.terminated {
            self.emit(&format!("br label %{cond_l}"));
        }
        self.start_block(&end_l);
        Ok(())
    }

    fn gen_for(
        &mut self,
        var: &str,
        start: &Expr,
        end: &Expr,
        inclusive: bool,
        step: &Expr,
        body: &Block,
    ) -> Result<(), Unsupported> {
        let sv = self.gen_expr(start)?;
        let si = self.tmp();
        self.emit(&format!("{si} = call i64 @zero_as_int_or(ptr {sv}, i64 0)"));
        let ev = self.gen_expr(end)?;
        let ei = self.tmp();
        self.emit(&format!("{ei} = call i64 @zero_as_int_or(ptr {ev}, i64 0)"));
        let stv = self.gen_expr(step)?;
        let sti = self.tmp();
        self.emit(&format!(
            "{sti} = call i64 @zero_as_int_or(ptr {stv}, i64 1)"
        ));
        let end_adj = if inclusive {
            let t = self.tmp();
            self.emit(&format!("{t} = add i64 {ei}, 1"));
            t
        } else {
            ei
        };
        let li = self.new_i64_slot();
        self.emit(&format!("store i64 {si}, ptr {li}"));

        let cond_l = self.label("fcond");
        let body_l = self.label("fbody");
        let inc_l = self.label("finc");
        let end_l = self.label("fend");
        self.emit(&format!("br label %{cond_l}"));

        self.start_block(&cond_l);
        let cur = self.tmp();
        self.emit(&format!("{cur} = load i64, ptr {li}"));
        let ge0 = self.tmp();
        self.emit(&format!("{ge0} = icmp sgt i64 {sti}, -1"));
        let lt = self.tmp();
        self.emit(&format!("{lt} = icmp slt i64 {cur}, {end_adj}"));
        let p1 = self.tmp();
        self.emit(&format!("{p1} = and i1 {ge0}, {lt}"));
        let neg = self.tmp();
        self.emit(&format!("{neg} = icmp slt i64 {sti}, 0"));
        let gt = self.tmp();
        self.emit(&format!("{gt} = icmp sgt i64 {cur}, {end_adj}"));
        let p2 = self.tmp();
        self.emit(&format!("{p2} = and i1 {neg}, {gt}"));
        let cb = self.tmp();
        self.emit(&format!("{cb} = or i1 {p1}, {p2}"));
        self.emit(&format!("br i1 {cb}, label %{body_l}, label %{end_l}"));

        self.start_block(&body_l);
        self.loops.push(LoopCtx {
            break_label: end_l.clone(),
            continue_label: inc_l.clone(),
        });
        self.scopes.push(HashMap::new());
        let slot = self.declare_var(var);
        let vz = self.tmp();
        self.emit(&format!("{vz} = call ptr @zero_int(i64 {cur})"));
        self.emit(&format!("store ptr {vz}, ptr {slot}"));
        self.gen_block(body)?;
        self.scopes.pop();
        self.loops.pop();
        if !self.terminated {
            self.emit(&format!("br label %{inc_l}"));
        }

        self.start_block(&inc_l);
        let cur2 = self.tmp();
        self.emit(&format!("{cur2} = load i64, ptr {li}"));
        let next = self.tmp();
        self.emit(&format!("{next} = add i64 {cur2}, {sti}"));
        self.emit(&format!("store i64 {next}, ptr {li}"));
        self.emit(&format!("br label %{cond_l}"));

        self.start_block(&end_l);
        Ok(())
    }

    fn gen_each(&mut self, var: &str, iter: &Expr, body: &Block) -> Result<(), Unsupported> {
        let it = self.gen_expr(iter)?;
        let end_l = self.label("eachend");
        let tag = self.tmp();
        self.emit(&format!("{tag} = call i32 @zero_tag(ptr {it})"));
        let is_int = self.tmp();
        self.emit(&format!("{is_int} = icmp eq i32 {tag}, 1"));
        let int_l = self.label("eachint");
        let chk_l = self.label("eachchk");
        self.emit(&format!("br i1 {is_int}, label %{int_l}, label %{chk_l}"));

        // int branch: for i in 0..n
        self.start_block(&int_l);
        let n = self.tmp();
        self.emit(&format!("{n} = call i64 @zero_as_int(ptr {it})"));
        let li = self.new_i64_slot();
        self.emit(&format!("store i64 0, ptr {li}"));
        let ic_l = self.label("eachicond");
        let ib_l = self.label("eachibody");
        let ii_l = self.label("eachiinc");
        self.emit(&format!("br label %{ic_l}"));
        self.start_block(&ic_l);
        let ci = self.tmp();
        self.emit(&format!("{ci} = load i64, ptr {li}"));
        let cmp = self.tmp();
        self.emit(&format!("{cmp} = icmp slt i64 {ci}, {n}"));
        self.emit(&format!("br i1 {cmp}, label %{ib_l}, label %{end_l}"));
        self.start_block(&ib_l);
        self.loops.push(LoopCtx {
            break_label: end_l.clone(),
            continue_label: ii_l.clone(),
        });
        self.scopes.push(HashMap::new());
        let slot = self.declare_var(var);
        let vz = self.tmp();
        self.emit(&format!("{vz} = call ptr @zero_int(i64 {ci})"));
        self.emit(&format!("store ptr {vz}, ptr {slot}"));
        self.gen_block(body)?;
        self.scopes.pop();
        self.loops.pop();
        if !self.terminated {
            self.emit(&format!("br label %{ii_l}"));
        }
        self.start_block(&ii_l);
        let c2 = self.tmp();
        self.emit(&format!("{c2} = load i64, ptr {li}"));
        let nx = self.tmp();
        self.emit(&format!("{nx} = add i64 {c2}, 1"));
        self.emit(&format!("store i64 {nx}, ptr {li}"));
        self.emit(&format!("br label %{ic_l}"));

        // string branch: for c in chars
        self.start_block(&chk_l);
        let is_str = self.tmp();
        self.emit(&format!("{is_str} = icmp eq i32 {tag}, 4"));
        let str_l = self.label("eachstr");
        self.emit(&format!("br i1 {is_str}, label %{str_l}, label %{end_l}"));
        self.start_block(&str_l);
        let sn = self.tmp();
        self.emit(&format!("{sn} = call i64 @zero_str_char_count(ptr {it})"));
        let si = self.new_i64_slot();
        self.emit(&format!("store i64 0, ptr {si}"));
        let sc_l = self.label("eachscond");
        let sb_l = self.label("eachsbody");
        let sxi_l = self.label("eachsinc");
        self.emit(&format!("br label %{sc_l}"));
        self.start_block(&sc_l);
        let cs = self.tmp();
        self.emit(&format!("{cs} = load i64, ptr {si}"));
        let cmps = self.tmp();
        self.emit(&format!("{cmps} = icmp slt i64 {cs}, {sn}"));
        self.emit(&format!("br i1 {cmps}, label %{sb_l}, label %{end_l}"));
        self.start_block(&sb_l);
        self.loops.push(LoopCtx {
            break_label: end_l.clone(),
            continue_label: sxi_l.clone(),
        });
        self.scopes.push(HashMap::new());
        let slot2 = self.declare_var(var);
        let chz = self.tmp();
        self.emit(&format!(
            "{chz} = call ptr @zero_str_char_at(ptr {it}, i64 {cs})"
        ));
        self.emit(&format!("store ptr {chz}, ptr {slot2}"));
        self.gen_block(body)?;
        self.scopes.pop();
        self.loops.pop();
        if !self.terminated {
            self.emit(&format!("br label %{sxi_l}"));
        }
        self.start_block(&sxi_l);
        let cs2 = self.tmp();
        self.emit(&format!("{cs2} = load i64, ptr {si}"));
        let ns = self.tmp();
        self.emit(&format!("{ns} = add i64 {cs2}, 1"));
        self.emit(&format!("store i64 {ns}, ptr {si}"));
        self.emit(&format!("br label %{sc_l}"));

        self.start_block(&end_l);
        Ok(())
    }

    fn gen_switch(
        &mut self,
        value: &Expr,
        arms: &[(Expr, Block)],
        default: Option<&Block>,
    ) -> Result<(), Unsupported> {
        let v = self.gen_expr(value)?;
        if arms.is_empty() && default.is_none() {
            return Ok(());
        }
        let end = self.label("swend");
        let mut check = self.label("swcheck");
        self.emit(&format!("br label %{check}"));
        for (av, ab) in arms {
            self.start_block(&check);
            let a = self.gen_expr(av)?;
            let eq = self.tmp();
            self.emit(&format!("{eq} = call ptr @zero_eq(ptr {v}, ptr {a})"));
            let cb = self.truthy_of(&eq);
            let arm_l = self.label("swarm");
            let next_l = self.label("swcheck");
            self.emit(&format!("br i1 {cb}, label %{arm_l}, label %{next_l}"));
            self.start_block(&arm_l);
            self.gen_block(ab)?;
            if !self.terminated {
                self.emit(&format!("br label %{end}"));
            }
            check = next_l;
        }
        self.start_block(&check);
        if let Some(db) = default {
            self.gen_block(db)?;
            if !self.terminated {
                self.emit(&format!("br label %{end}"));
            }
        } else {
            self.emit(&format!("br label %{end}"));
        }
        self.start_block(&end);
        Ok(())
    }

    // ---- expressions ----

    fn gen_expr(&mut self, e: &Expr) -> Result<String, Unsupported> {
        match e {
            Expr::Int(n, _) => {
                let t = self.tmp();
                self.emit(&format!("{t} = call ptr @zero_int(i64 {n})"));
                Ok(t)
            }
            Expr::Float(f, _) => {
                let t = self.tmp();
                self.emit(&format!(
                    "{t} = call ptr @zero_float(double 0x{:016X})",
                    f.to_bits()
                ));
                Ok(t)
            }
            Expr::Str(s, _) => {
                let name = self.str_const(s);
                let t = self.tmp();
                self.emit(&format!(
                    "{t} = call ptr @zero_str(ptr {name}, i64 {})",
                    s.len()
                ));
                Ok(t)
            }
            Expr::Bool(b, _) => {
                let t = self.tmp();
                self.emit(&format!(
                    "{t} = call ptr @zero_bool(i32 {})",
                    if *b { 1 } else { 0 }
                ));
                Ok(t)
            }
            Expr::Nil(_) => {
                let t = self.tmp();
                self.emit(&format!("{t} = call ptr @zero_nil()"));
                Ok(t)
            }
            Expr::Ident(name, _) => {
                let Some(slot) = self.lookup(name) else {
                    return Err(Unsupported(format!("unknown variable '{name}'")));
                };
                let t = self.tmp();
                self.emit(&format!("{t} = load ptr, ptr {slot}"));
                Ok(t)
            }
            Expr::TypeTo { ty, value, .. } => {
                let v = self.gen_expr(value)?;
                let fname = match ty {
                    ZType::Int => "zero_to_int",
                    ZType::Float => "zero_to_float",
                    ZType::Str => "zero_to_str",
                    ZType::Bool => "zero_to_bool",
                };
                let t = self.tmp();
                self.emit(&format!("{t} = call ptr @{fname}(ptr {v})"));
                Ok(t)
            }
            Expr::Call { callee, args, .. } => self.gen_call(callee, args),
            Expr::NetCall { member, .. } => Err(Unsupported(format!("net.{member} (network)"))),
            Expr::ServerCall { member, .. } => {
                Err(Unsupported(format!("server.{member} (server)")))
            }
            Expr::WinOp { .. } => Err(Unsupported("window ops (`win`)".into())),
            Expr::Binary { op, lhs, rhs, .. } => self.gen_binary(*op, lhs, rhs),
            Expr::Unary { op, operand, .. } => {
                let o = self.gen_expr(operand)?;
                let fname = match op {
                    UnOp::Neg => "zero_neg",
                    UnOp::Not => "zero_not",
                };
                let t = self.tmp();
                self.emit(&format!("{t} = call ptr @{fname}(ptr {o})"));
                Ok(t)
            }
        }
    }

    fn gen_binary(&mut self, op: BinOp, lhs: &Expr, rhs: &Expr) -> Result<String, Unsupported> {
        match op {
            BinOp::And => self.gen_logic(true, lhs, rhs),
            BinOp::Or => self.gen_logic(false, lhs, rhs),
            BinOp::PathJoin => {
                let a = self.gen_expr(lhs)?;
                let b = self.gen_expr(rhs)?;
                let t = self.tmp();
                self.emit(&format!("{t} = call ptr @zpath_join(ptr {a}, ptr {b})"));
                Ok(t)
            }
            _ => {
                let f = match op {
                    BinOp::Add => "zero_add",
                    BinOp::Sub => "zero_sub",
                    BinOp::Mul => "zero_mul",
                    BinOp::Div => "zero_div",
                    BinOp::Rem => "zero_rem",
                    BinOp::Eq => "zero_eq",
                    BinOp::Ne => "zero_ne",
                    BinOp::Lt => "zero_lt",
                    BinOp::Le => "zero_le",
                    BinOp::Gt => "zero_gt",
                    BinOp::Ge => "zero_ge",
                    _ => unreachable!(),
                };
                let a = self.gen_expr(lhs)?;
                let b = self.gen_expr(rhs)?;
                let t = self.tmp();
                self.emit(&format!("{t} = call ptr @{f}(ptr {a}, ptr {b})"));
                Ok(t)
            }
        }
    }

    fn gen_logic(&mut self, is_and: bool, lhs: &Expr, rhs: &Expr) -> Result<String, Unsupported> {
        let l = self.gen_expr(lhs)?;
        let lc = self.truthy_of(&l);
        let rhs_l = self.label(if is_and { "and_rhs" } else { "or_rhs" });
        let short_l = self.label(if is_and { "and_short" } else { "or_short" });
        if is_and {
            self.emit(&format!("br i1 {lc}, label %{rhs_l}, label %{short_l}"));
        } else {
            self.emit(&format!("br i1 {lc}, label %{short_l}, label %{rhs_l}"));
        }
        self.start_block(&rhs_l);
        let r = self.gen_expr(rhs)?;
        let rt = self.tmp();
        self.emit(&format!("{rt} = call i32 @zero_truthy(ptr {r})"));
        let rb = self.tmp();
        self.emit(&format!("{rb} = call ptr @zero_bool(i32 {rt})"));
        let end_l = self.label("logic_end");
        self.emit(&format!("br label %{end_l}"));
        self.start_block(&short_l);
        let sb = self.tmp();
        self.emit(&format!(
            "{sb} = call ptr @zero_bool(i32 {})",
            if is_and { 0 } else { 1 }
        ));
        self.emit(&format!("br label %{end_l}"));
        self.start_block(&end_l);
        let res = self.tmp();
        self.emit(&format!(
            "{res} = phi ptr [ {rb}, %{rhs_l} ], [ {sb}, %{short_l} ]"
        ));
        Ok(res)
    }

    fn gen_args_array(&mut self, args: &[Expr]) -> Result<(String, usize), Unsupported> {
        if args.is_empty() {
            return Ok(("null".to_string(), 0));
        }
        let n = args.len();
        let arr = self.new_ptr_array(n);
        for (i, a) in args.iter().enumerate() {
            let v = self.gen_expr(a)?;
            let gep = self.tmp();
            self.emit(&format!(
                "{gep} = getelementptr [{n} x ptr], ptr {arr}, i64 0, i64 {i}"
            ));
            self.emit(&format!("store ptr {v}, ptr {gep}"));
        }
        Ok((arr, n))
    }

    fn gen_print_call(&mut self, callee: &str, args: &[Expr]) -> Result<String, Unsupported> {
        if args.is_empty() {
            return Err(Unsupported(format!("{callee} requires a format string")));
        }
        let is_input = callee == "input";
        let lit = match &args[0] {
            Expr::Str(s, _) => Some((self.str_const(s), s.len())),
            _ => None,
        };
        let dynv = if lit.is_none() {
            Some(self.gen_expr(&args[0])?)
        } else {
            None
        };
        let (arr, argc) = self.gen_args_array(&args[1..])?;
        if !is_input {
            match &lit {
                Some((name, len)) => self.emit(&format!(
                    "call void @zero_print_fmt(ptr {name}, i64 {len}, ptr {arr}, i64 {argc})"
                )),
                None => {
                    let fv = dynv.as_ref().unwrap();
                    self.emit(&format!(
                        "call void @zero_print_dyn(ptr {fv}, ptr {arr}, i64 {argc})"
                    ));
                }
            }
            let t = self.tmp();
            self.emit(&format!("{t} = call ptr @zero_nil()"));
            Ok(t)
        } else {
            let t = self.tmp();
            match &lit {
                Some((name, len)) => self.emit(&format!(
                    "{t} = call ptr @zero_input_fmt(ptr {name}, i64 {len}, ptr {arr}, i64 {argc})"
                )),
                None => {
                    let fv = dynv.as_ref().unwrap();
                    self.emit(&format!(
                        "{t} = call ptr @zero_input_dyn(ptr {fv}, ptr {arr}, i64 {argc})"
                    ));
                }
            }
            Ok(t)
        }
    }

    fn gen_call(&mut self, callee: &str, args: &[Expr]) -> Result<String, Unsupported> {
        match callee {
            "call_rust" => return Err(Unsupported("call_rust (raw Rust)".into())),
            "call_sys" => {
                if args.len() != 1 {
                    return Err(Unsupported("call_sys arity".into()));
                }
                let a = self.gen_expr(&args[0])?;
                let t = self.tmp();
                self.emit(&format!("{t} = call ptr @zero_call_sys(ptr {a})"));
                return Ok(t);
            }
            _ => {}
        }
        if self.loader.io_imported {
            match callee {
                "print" | "input" => return self.gen_print_call(callee, args),
                "input_s" => {
                    let t = self.tmp();
                    self.emit(&format!("{t} = call ptr @zero_input_s()"));
                    return Ok(t);
                }
                "set_stream" | "streaming" | "stop_streaming" => {
                    return Err(Unsupported(format!("io.{callee} (streams)")));
                }
                _ => {}
            }
        }
        if let Some(&arity) = self.defs.get(callee) {
            if args.len() != arity {
                return Err(Unsupported(format!(
                    "call to '{callee}' with {} args (expects {arity})",
                    args.len()
                )));
            }
            let mut vals = Vec::with_capacity(args.len());
            for a in args {
                vals.push(format!("ptr {}", self.gen_expr(a)?));
            }
            let t = self.tmp();
            self.emit(&format!("{t} = call ptr @zv_{callee}({})", vals.join(", ")));
            return Ok(t);
        }
        if let Some(&(_, arity)) = RUNTIME_FNS.iter().find(|(n, _)| *n == callee) {
            if args.len() != arity {
                return Err(Unsupported(format!(
                    "runtime call '{callee}' with {} args (expects {arity})",
                    args.len()
                )));
            }
            let mut vals = Vec::with_capacity(args.len());
            for a in args {
                vals.push(format!("ptr {}", self.gen_expr(a)?));
            }
            let t = self.tmp();
            self.emit(&format!("{t} = call ptr @{callee}({})", vals.join(", ")));
            return Ok(t);
        }
        Err(Unsupported(format!(
            "call to '{callee}' (needs the Rust backend)"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn gen(src: &str) -> Result<String, Unsupported> {
        let prog = zeroc_parser::parse(src, "test.zero").unwrap();
        let mut loader = Loader::new(Path::new("."));
        loader.register_main(&prog, "test.zero").unwrap();
        loader.load(&prog, "test.zero").unwrap();
        generate(&prog, &loader).map(|m| m.ir)
    }

    #[test]
    fn emits_core_module() {
        let ir = gen(
            "import io\nfunc greet(name<string>): {\n    print(\"Hi, {}!\\n\", name)\n}\ngreet(\"Zero\")\n",
        )
        .unwrap();
        assert!(ir.contains("define ptr @zv_greet(ptr %arg0)"));
        assert!(ir.contains("define i32 @main()"));
        assert!(ir.contains("call void @zero_print_fmt"));
        assert!(ir.contains("call void @zero_check_type"));
    }

    #[test]
    fn emits_arithmetic_and_strings() {
        let ir = gen("import io\nx = 1 + 2 * 3\ny = \"a\" + \"b\"\nprint(\"{}\\n\", x)\n").unwrap();
        assert!(ir.contains("call ptr @zero_mul"));
        assert!(ir.contains("call ptr @zero_add"));
        assert!(ir.contains("call ptr @zero_str"));
    }

    #[test]
    fn emits_control_flow() {
        let ir = gen(
            "import io\nimport control\nx = 3\ny = x > 0 and x < 10\nif x > 0:\n    print(\"pos\\n\")\nwhile x > 0:\n    x = x - 1\nfor i in 0..3:\n    print(\"{}\\n\", i)\nswitch x:\n    case 1:\n        print(\"one\\n\")\n    default:\n        print(\"other\\n\")\n",
        )
        .unwrap();
        assert!(ir.contains("icmp ne i32"));
        assert!(ir.contains("call ptr @zero_sub"));
        assert!(ir.contains("call ptr @zero_eq"));
        assert!(ir.contains("phi ptr"));
    }

    #[test]
    fn unsupported_constructs_are_rejected() {
        assert!(gen("func main(): { call_rust(\"let x = 1;\") }").is_err());
        assert!(gen("import win\nfunc main(): { w<win> = {x=1}\nw.update() }").is_err());
    }

    #[test]
    fn records_target_triple() {
        let prog = zeroc_parser::parse("1 + 2\n", "test.zero").unwrap();
        let mut loader = Loader::new(Path::new("."));
        loader.register_main(&prog, "test.zero").unwrap();
        loader.load(&prog, "test.zero").unwrap();
        let ir = generate_for(&prog, &loader, Some("x86_64-unknown-linux-musl"))
            .unwrap()
            .ir;
        assert!(ir.contains("target triple = \"x86_64-unknown-linux-musl\""));
    }

    #[test]
    fn runtime_decls_are_present() {
        let ir = gen("1 + 2\n").unwrap();
        assert!(ir.contains("declare ptr @zero_add(ptr, ptr)"));
        assert!(ir.contains("declare ptr @zadd(ptr, ptr)"));
    }

    #[test]
    fn ir_builds_and_runs_with_clang() {
        if std::process::Command::new("clang")
            .arg("--version")
            .output()
            .is_err()
        {
            eprintln!("clang not available; skipping end-to-end LLVM test");
            return;
        }
        let ir = gen("import io\nprint(\"hi {}\\n\", 1 + 2)\n").unwrap();
        let dir = std::env::temp_dir().join(format!("zeroc_llvm_e2e_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ll = dir.join("prog.ll");
        let rt = dir.join("runtime.c");
        let exe = dir.join(if cfg!(windows) { "prog.exe" } else { "prog" });
        std::fs::write(&ll, &ir).unwrap();
        std::fs::write(&rt, RUNTIME_C).unwrap();
        let mut cmd = std::process::Command::new("clang");
        cmd.arg("-Wno-override-module")
            .arg(&ll)
            .arg(&rt)
            .arg("-o")
            .arg(&exe);
        #[cfg(not(windows))]
        cmd.arg("-lm");
        assert!(
            cmd.status().unwrap().success(),
            "clang failed to build the module"
        );
        let out = std::process::Command::new(&exe).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "hi 3");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
