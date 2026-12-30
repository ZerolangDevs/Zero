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

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use zeroc_ast::{BinOp, Block, Expr, Function, Item, Program, ScopeKind, Stmt, UnOp, ZType};
use zeroc_import::scope::BOOT_FUNCTIONS;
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
        f.write_str(&zeroc_i18n::localize(&self.0))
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
declare { i64, i1 } @llvm.sadd.with.overflow.i64(i64, i64)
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
declare void @zero_check_step(i64)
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
declare void @zero_set_args(i32, ptr)
declare ptr @zero_boot_argc()
declare ptr @zero_boot_arg(ptr)
declare ptr @zero_boot_locale()
declare ptr @zero_boot_read_file(ptr)
declare ptr @zero_boot_write_file(ptr, ptr)
declare ptr @zero_boot_exit(ptr)
declare ptr @zero_boot_eprint(ptr)
declare ptr @zero_list_new()
declare ptr @zero_list_get(ptr, ptr)
declare ptr @zero_list_set(ptr, ptr, ptr)
declare ptr @zero_list_child(ptr, ptr)
declare ptr @zero_list_len(ptr)
declare ptr @zero_list_pop(ptr)
declare ptr @zero_list_sort(ptr)
declare ptr @zero_boot_list_new()
declare ptr @zero_boot_list_push(ptr, ptr)
declare ptr @zero_boot_list_len(ptr)
declare ptr @zero_boot_list_get(ptr, ptr)
declare ptr @zero_boot_list_set(ptr, ptr, ptr)
declare ptr @zero_boot_list_pop(ptr)
declare ptr @zero_boot_sb_new()
declare ptr @zero_boot_sb_append(ptr, ptr)
declare ptr @zero_boot_sb_append_int(ptr, ptr)
declare ptr @zero_boot_sb_finish(ptr)
declare ptr @zero_boot_char_code_at(ptr, ptr)
declare ptr @zero_boot_chr(ptr)
declare ptr @zero_boot_byte_len(ptr)
declare ptr @zero_boot_byte_at(ptr, ptr)
declare ptr @zero_boot_byte_substr(ptr, ptr, ptr)
declare ptr @zero_boot_env(ptr)
declare ptr @zero_boot_file_exists(ptr)
declare ptr @zero_boot_current_dir()
declare ptr @zero_boot_map_new()
declare ptr @zero_boot_map_set(ptr, ptr, ptr)
declare ptr @zero_boot_map_get(ptr, ptr)
declare ptr @zero_boot_map_has(ptr, ptr)
declare ptr @zero_boot_map_del(ptr, ptr)
declare ptr @zero_boot_map_len(ptr)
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
    g.int_specs = compute_int_specs(prog, loader, &g.defs);
    for f in prog.functions() {
        g.gen_function(f)?;
        if g.int_specs.contains(&f.name) {
            g.gen_int_function(f)?;
        }
    }
    for (_, hp) in &loader.zero_headers {
        for f in hp.functions() {
            g.gen_function(f)?;
            if g.int_specs.contains(&f.name) {
                g.gen_int_function(f)?;
            }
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

/// LLVM symbol for a user function. ASCII identifier-safe names stay readable;
/// non-ASCII identifiers are quoted and byte-escaped so LLVM/clang accepts them.
fn user_symbol(name: &str, suffix: &str) -> String {
    let full = format!("zv_{name}{suffix}");
    if full
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    {
        return format!("@{full}");
    }
    let mut out = String::from("@\"");
    for byte in full.bytes() {
        if byte.is_ascii_alphanumeric() || byte == b'_' {
            out.push(byte as char);
        } else {
            let _ = write!(out, "\\{:02X}", byte);
        }
    }
    out.push('"');
    out
}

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

fn is_reserved_builtin(name: &str) -> bool {
    matches!(
        name,
        "call_rust"
            | "call_sys"
            | "print"
            | "input"
            | "input_s"
            | "set_stream"
            | "streaming"
            | "stop_streaming"
            | "sort"
            | "listLen"
            | "listPop"
    )
}

/// Scope tracker for the conservative integer-specialization validator.
#[derive(Default)]
struct IntScope {
    scopes: Vec<HashSet<String>>,
    seen: HashSet<String>,
}

impl IntScope {
    fn with_base() -> Self {
        Self {
            scopes: vec![HashSet::new()],
            seen: HashSet::new(),
        }
    }

    fn push(&mut self) {
        self.scopes.push(HashSet::new());
    }

    fn pop(&mut self) {
        self.scopes.pop();
    }

    fn visible(&self, name: &str) -> bool {
        self.scopes.iter().rev().any(|s| s.contains(name))
    }

    fn declare(&mut self, name: &str) -> bool {
        if !self.seen.insert(name.to_string()) {
            return false;
        }
        self.scopes
            .last_mut()
            .expect("int scope stack")
            .insert(name.to_string());
        true
    }

    fn assign(&mut self, name: &str) -> bool {
        if self.visible(name) {
            return true;
        }
        if self.seen.contains(name) {
            return false;
        }
        self.declare(name)
    }
}

fn int_expr_ok_ast(
    e: &Expr,
    scope: &IntScope,
    eligible: &HashSet<String>,
    defs: &HashMap<String, usize>,
) -> bool {
    match e {
        Expr::Int(..) => true,
        Expr::Ident(n, _) => scope.visible(n),
        Expr::Unary {
            op: UnOp::Neg,
            operand,
            ..
        } => int_expr_ok_ast(operand, scope, eligible, defs),
        Expr::Binary {
            op: BinOp::Add | BinOp::Sub | BinOp::Mul,
            lhs,
            rhs,
            ..
        } => {
            int_expr_ok_ast(lhs, scope, eligible, defs)
                && int_expr_ok_ast(rhs, scope, eligible, defs)
        }
        Expr::Call { callee, args, .. } => {
            eligible.contains(callee)
                && !is_reserved_builtin(callee)
                && defs.get(callee) == Some(&args.len())
                && args
                    .iter()
                    .all(|a| int_expr_ok_ast(a, scope, eligible, defs))
        }
        _ => false,
    }
}

fn int_cond_ok_ast(
    e: &Expr,
    scope: &IntScope,
    eligible: &HashSet<String>,
    defs: &HashMap<String, usize>,
) -> bool {
    match e {
        Expr::Bool(..) => true,
        Expr::Unary {
            op: UnOp::Not,
            operand,
            ..
        } => int_cond_ok_ast(operand, scope, eligible, defs),
        Expr::Binary {
            op: BinOp::And | BinOp::Or,
            lhs,
            rhs,
            ..
        } => {
            int_cond_ok_ast(lhs, scope, eligible, defs)
                && int_cond_ok_ast(rhs, scope, eligible, defs)
        }
        Expr::Binary { op, lhs, rhs, .. } if int_cmp_pred(*op).is_some() => {
            int_expr_ok_ast(lhs, scope, eligible, defs)
                && int_expr_ok_ast(rhs, scope, eligible, defs)
        }
        _ => int_expr_ok_ast(e, scope, eligible, defs),
    }
}

fn validate_int_block(
    block: &Block,
    scope: &mut IntScope,
    eligible: &HashSet<String>,
    defs: &HashMap<String, usize>,
) -> bool {
    let Block::Stmts(stmts) = block else {
        return false;
    };
    scope.push();
    let ok = stmts
        .iter()
        .all(|s| validate_int_stmt(s, scope, eligible, defs));
    scope.pop();
    ok
}

fn validate_int_stmt(
    stmt: &Stmt,
    scope: &mut IntScope,
    eligible: &HashSet<String>,
    defs: &HashMap<String, usize>,
) -> bool {
    match stmt {
        Stmt::Assign { name, value, .. } => {
            int_expr_ok_ast(value, scope, eligible, defs) && scope.assign(name)
        }
        Stmt::Expr(e) => int_expr_ok_ast(e, scope, eligible, defs),
        Stmt::Return { value: Some(e) } => int_expr_ok_ast(e, scope, eligible, defs),
        Stmt::Return { value: None } => false,
        Stmt::Break { .. } | Stmt::Continue { .. } => true,
        Stmt::Scope {
            kind: ScopeKind::HighLevel,
            block,
            ..
        } => validate_int_block(block, scope, eligible, defs),
        Stmt::Scope {
            kind: ScopeKind::LowLevel,
            ..
        } => false,
        Stmt::If {
            cond,
            then,
            else_ifs,
            else_branch,
        } => {
            if !int_cond_ok_ast(cond, scope, eligible, defs) {
                return false;
            }
            if !validate_int_block(then, scope, eligible, defs) {
                return false;
            }
            for (c, b) in else_ifs {
                if !int_cond_ok_ast(c, scope, eligible, defs)
                    || !validate_int_block(b, scope, eligible, defs)
                {
                    return false;
                }
            }
            if let Some(b) = else_branch {
                if !validate_int_block(b, scope, eligible, defs) {
                    return false;
                }
            }
            true
        }
        Stmt::While { cond, body } => {
            int_cond_ok_ast(cond, scope, eligible, defs)
                && validate_int_block(body, scope, eligible, defs)
        }
        Stmt::For {
            var,
            start,
            end,
            step,
            body,
            ..
        } => {
            if !int_expr_ok_ast(start, scope, eligible, defs)
                || !int_expr_ok_ast(end, scope, eligible, defs)
                || !int_expr_ok_ast(step, scope, eligible, defs)
            {
                return false;
            }
            scope.push();
            let ok = scope.declare(var) && validate_int_block(body, scope, eligible, defs);
            scope.pop();
            ok
        }
        _ => false,
    }
}

fn stmt_always_returns(stmt: &Stmt) -> bool {
    match stmt {
        Stmt::Return { .. } => true,
        Stmt::Scope {
            kind: ScopeKind::HighLevel,
            block,
            ..
        } => block_always_returns(block),
        Stmt::If {
            then,
            else_ifs,
            else_branch: Some(eb),
            ..
        } => {
            block_always_returns(then)
                && else_ifs.iter().all(|(_, b)| block_always_returns(b))
                && block_always_returns(eb)
        }
        _ => false,
    }
}

fn block_always_returns(block: &Block) -> bool {
    match block {
        Block::Stmts(stmts) => stmts.iter().any(stmt_always_returns),
        Block::Raw(_) => false,
    }
}

fn can_int_specialize(
    f: &Function,
    eligible: &HashSet<String>,
    defs: &HashMap<String, usize>,
) -> bool {
    if f.name == "main" || is_reserved_builtin(&f.name) {
        return false;
    }
    if !f
        .params
        .iter()
        .all(|p| matches!(p.ty, None | Some(ZType::Int)))
    {
        return false;
    }
    if !matches!(f.ret, None | Some(ZType::Int)) {
        return false;
    }
    if !block_always_returns(&f.body) {
        return false;
    }
    let mut scope = IntScope::with_base();
    for p in &f.params {
        if !scope.declare(&p.name) {
            return false;
        }
    }
    validate_int_block(&f.body, &mut scope, eligible, defs)
}

/// Greatest fixed point of functions that can be compiled to raw i64 code.
fn compute_int_specs(
    prog: &Program,
    loader: &Loader,
    defs: &HashMap<String, usize>,
) -> HashSet<String> {
    let mut funcs: Vec<&Function> = prog.functions().collect();
    for (_, hp) in &loader.zero_headers {
        funcs.extend(hp.functions());
    }
    let mut eligible: HashSet<String> = HashSet::new();
    for f in &funcs {
        if f.name != "main"
            && !is_reserved_builtin(&f.name)
            && f.params
                .iter()
                .all(|p| matches!(p.ty, None | Some(ZType::Int)))
            && matches!(f.ret, None | Some(ZType::Int))
        {
            eligible.insert(f.name.clone());
        }
    }
    loop {
        let mut removed = Vec::new();
        for name in &eligible {
            let ok = funcs
                .iter()
                .find(|f| f.name == *name)
                .map(|f| can_int_specialize(f, &eligible, defs))
                .unwrap_or(false);
            if !ok {
                removed.push(name.clone());
            }
        }
        if removed.is_empty() {
            break;
        }
        for name in removed {
            eligible.remove(&name);
        }
    }
    eligible
}

/// Variables unboxed for one numeric `for` loop fast path.
struct FastForPlan {
    /// Variables kept in raw i64 slots inside the fast loop.
    unboxed: Vec<String>,
    /// Outer variables whose Int tag is checked before entering the fast loop.
    guard: Vec<String>,
    /// Outer variables written in the body; boxed back when the fast loop exits.
    writeback: Vec<String>,
    /// Whether the loop variable itself is unboxed.
    loop_var_fast: bool,
    /// Whether the body mentions the loop variable at all.
    mention_loop_var: bool,
}

/// AST scan used to plan the numeric `for` fast loop.
struct ForScan<'a> {
    assignments: Vec<(String, &'a Expr)>,
    inner_decls: HashSet<String>,
    idents: HashSet<String>,
    /// Any list syntax disables the numeric `for` unboxing fast path.
    has_list: bool,
}

/// Record identifiers used by an expression. Returns true when the expression
/// contains list indexing (which forces the boxed loop path).
fn scan_expr_idents(e: &Expr, out: &mut HashSet<String>) -> bool {
    match e {
        Expr::Ident(n, _) => {
            out.insert(n.clone());
            false
        }
        Expr::Int(..) | Expr::Float(..) | Expr::Str(..) | Expr::Bool(..) | Expr::Nil(_) => false,
        Expr::Call { args, .. } | Expr::NetCall { args, .. } | Expr::ServerCall { args, .. } => {
            let mut has_list = false;
            for a in args {
                has_list |= scan_expr_idents(a, out);
            }
            has_list
        }
        Expr::TypeTo { value, .. } => scan_expr_idents(value, out),
        Expr::WinOp { args, .. } => {
            let mut has_list = false;
            for (_, a) in args {
                has_list |= scan_expr_idents(a, out);
            }
            has_list
        }
        Expr::Binary { lhs, rhs, .. } => {
            let left = scan_expr_idents(lhs, out);
            let right = scan_expr_idents(rhs, out);
            left || right
        }
        Expr::Unary { operand, .. } => scan_expr_idents(operand, out),
        Expr::Index { base, index, .. } => {
            scan_expr_idents(base, out);
            scan_expr_idents(index, out);
            true
        }
    }
}

fn scan_stmt_for<'a>(stmt: &'a Stmt, scan: &mut ForScan<'a>) {
    match stmt {
        Stmt::Assign { name, value, .. } => {
            scan.idents.insert(name.clone());
            scan.assignments.push((name.clone(), value));
            scan.has_list |= scan_expr_idents(value, &mut scan.idents);
        }
        Stmt::ListDecl { name, .. } => {
            scan.inner_decls.insert(name.clone());
            scan.has_list = true;
        }
        Stmt::IndexAssign { target, value, .. } => {
            scan.has_list = true;
            scan_expr_idents(target, &mut scan.idents);
            scan_expr_idents(value, &mut scan.idents);
        }
        Stmt::Expr(e) => scan.has_list |= scan_expr_idents(e, &mut scan.idents),
        Stmt::Return { value } => {
            if let Some(e) = value {
                scan.has_list |= scan_expr_idents(e, &mut scan.idents);
            }
        }
        Stmt::WinCreate { args, .. } => {
            for (_, e) in args {
                scan.has_list |= scan_expr_idents(e, &mut scan.idents);
            }
        }
        Stmt::Break { .. } | Stmt::Continue { .. } => {}
        Stmt::Scope { block, .. } => scan_block_for(block, scan),
        Stmt::If {
            cond,
            then,
            else_ifs,
            else_branch,
        } => {
            scan.has_list |= scan_expr_idents(cond, &mut scan.idents);
            scan_block_for(then, scan);
            for (c, b) in else_ifs {
                scan.has_list |= scan_expr_idents(c, &mut scan.idents);
                scan_block_for(b, scan);
            }
            if let Some(b) = else_branch {
                scan_block_for(b, scan);
            }
        }
        Stmt::While { cond, body } => {
            scan.has_list |= scan_expr_idents(cond, &mut scan.idents);
            scan_block_for(body, scan);
        }
        Stmt::For {
            var,
            start,
            end,
            step,
            body,
            ..
        } => {
            scan.inner_decls.insert(var.clone());
            scan.has_list |= scan_expr_idents(start, &mut scan.idents);
            scan.has_list |= scan_expr_idents(end, &mut scan.idents);
            scan.has_list |= scan_expr_idents(step, &mut scan.idents);
            scan_block_for(body, scan);
        }
        Stmt::Each { var, iter, body } => {
            scan.inner_decls.insert(var.clone());
            scan.has_list |= scan_expr_idents(iter, &mut scan.idents);
            scan_block_for(body, scan);
        }
        Stmt::Switch {
            value,
            arms,
            default,
        } => {
            scan.has_list |= scan_expr_idents(value, &mut scan.idents);
            for (v, b) in arms {
                scan.has_list |= scan_expr_idents(v, &mut scan.idents);
                scan_block_for(b, scan);
            }
            if let Some(b) = default {
                scan_block_for(b, scan);
            }
        }
        Stmt::Try {
            body,
            catch_var,
            catch_body,
        } => {
            scan_block_for(body, scan);
            if let Some(v) = catch_var {
                scan.inner_decls.insert(v.clone());
            }
            if let Some(b) = catch_body {
                scan_block_for(b, scan);
            }
        }
    }
}

fn scan_block_for<'a>(block: &'a Block, scan: &mut ForScan<'a>) {
    if let Block::Stmts(stmts) = block {
        for s in stmts {
            scan_stmt_for(s, scan);
        }
    }
}

fn block_mentions(block: &Block, name: &str) -> bool {
    let mut scan = ForScan {
        assignments: Vec::new(),
        inner_decls: HashSet::new(),
        idents: HashSet::new(),
        has_list: false,
    };
    scan_block_for(block, &mut scan);
    scan.idents.contains(name)
}

/// Flatten a `base[i][j]...` chain into its root variable name and the
/// index expressions in left-to-right order.
fn flatten_index<'a>(expr: &'a Expr, out: &mut Vec<&'a Expr>) -> Option<&'a str> {
    match expr {
        Expr::Ident(name, _) => Some(name.as_str()),
        Expr::Index { base, index, .. } => {
            let root = flatten_index(base, out)?;
            out.push(index);
            Some(root)
        }
        _ => None,
    }
}

/// True when `e` only uses integer literals, identifiers and the operators
/// that always yield an integer when both operands are integers.
fn int_expr_leaves(e: &Expr, out: &mut Vec<String>) -> bool {
    match e {
        Expr::Int(..) => true,
        Expr::Ident(n, _) => {
            out.push(n.clone());
            true
        }
        Expr::Unary {
            op: UnOp::Neg,
            operand,
            ..
        } => int_expr_leaves(operand, out),
        Expr::Binary {
            op: BinOp::Add | BinOp::Sub | BinOp::Mul,
            lhs,
            rhs,
            ..
        } => int_expr_leaves(lhs, out) && int_expr_leaves(rhs, out),
        _ => false,
    }
}

fn int_cmp_pred(op: BinOp) -> Option<&'static str> {
    match op {
        BinOp::Eq => Some("eq"),
        BinOp::Ne => Some("ne"),
        BinOp::Lt => Some("slt"),
        BinOp::Le => Some("sle"),
        BinOp::Gt => Some("sgt"),
        BinOp::Ge => Some("sge"),
        _ => None,
    }
}

struct LoopCtx {
    break_label: String,
    continue_label: String,
}

struct Gen<'a> {
    loader: &'a Loader,
    /// Zero function name -> parameter count.
    defs: HashMap<String, usize>,
    /// Functions that also get a raw-i64 specialization.
    int_specs: HashSet<String>,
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
    /// Variables held as raw i64 slots inside the current numeric fast loop.
    fast_vars: HashMap<String, String>,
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
            int_specs: HashSet::new(),
            funcs: String::new(),
            globals: Vec::new(),
            tmp: 0,
            label_n: 0,
            allocas: String::new(),
            body: String::new(),
            terminated: false,
            scopes: Vec::new(),
            fast_vars: HashMap::new(),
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
        self.fast_vars.clear();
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

    fn new_i1_slot(&mut self) -> String {
        self.tmp += 1;
        let reg = format!("%v{}", self.tmp);
        let _ = writeln!(self.allocas, "  {} = alloca i1", reg);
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
            "define ptr {}({}) {{",
            user_symbol(&f.name, ""),
            params.join(", ")
        ));
        Ok(())
    }

    // ---- raw i64 function specialization ----

    /// Emit `define i64 @zv_<name>__i64(...)`, the unboxed version of a pure
    /// integer function. Call sites only enter it when every argument is an Int
    /// ZVal, and the validator guarantees the body stays integer-valued.
    fn gen_int_function(&mut self, f: &Function) -> Result<(), Unsupported> {
        let Block::Stmts(stmts) = &f.body else {
            return Err(Unsupported(format!("cannot specialize '{}'", f.name)));
        };
        self.begin_fn();
        let mut params = Vec::new();
        for (i, p) in f.params.iter().enumerate() {
            params.push(format!("i64 %arg{i}"));
            let slot = self.new_i64_slot();
            self.emit(&format!("store i64 %arg{i}, ptr {slot}"));
            self.fast_vars.insert(p.name.clone(), slot);
        }
        for s in stmts {
            if self.terminated {
                break;
            }
            self.gen_spec_stmt(s)?;
        }
        if !self.terminated {
            self.emit("ret i64 0");
        }
        self.fast_vars.clear();
        self.end_fn(&format!(
            "define i64 {}({}) {{",
            user_symbol(&f.name, "__i64"),
            params.join(", ")
        ));
        Ok(())
    }

    fn gen_spec_expr(&mut self, e: &Expr) -> Result<String, Unsupported> {
        match e {
            Expr::Int(n, _) => Ok(n.to_string()),
            Expr::Ident(n, _) => {
                let Some(slot) = self.fast_vars.get(n).cloned() else {
                    return Err(Unsupported(format!("unknown int variable '{n}'")));
                };
                let t = self.tmp();
                self.emit(&format!("{t} = load i64, ptr {slot}"));
                Ok(t)
            }
            Expr::Unary {
                op: UnOp::Neg,
                operand,
                ..
            } => {
                let v = self.gen_spec_expr(operand)?;
                let t = self.tmp();
                self.emit(&format!("{t} = sub i64 0, {v}"));
                Ok(t)
            }
            Expr::Binary { op, lhs, rhs, .. } => {
                let ins = match op {
                    BinOp::Add => "add",
                    BinOp::Sub => "sub",
                    BinOp::Mul => "mul",
                    _ => return Err(Unsupported("unsupported integer operator".into())),
                };
                let a = self.gen_spec_expr(lhs)?;
                let b = self.gen_spec_expr(rhs)?;
                let t = self.tmp();
                self.emit(&format!("{t} = {ins} i64 {a}, {b}"));
                Ok(t)
            }
            Expr::Call { callee, args, .. } => {
                if !self.int_specs.contains(callee) {
                    return Err(Unsupported(format!(
                        "no integer specialization for '{callee}'"
                    )));
                }
                let mut vals = Vec::with_capacity(args.len());
                for a in args {
                    vals.push(format!("i64 {}", self.gen_spec_expr(a)?));
                }
                let t = self.tmp();
                self.emit(&format!(
                    "{t} = call i64 {}({})",
                    user_symbol(callee, "__i64"),
                    vals.join(", ")
                ));
                Ok(t)
            }
            _ => Err(Unsupported(
                "unsupported expression in integer function".into(),
            )),
        }
    }

    fn gen_spec_cond(&mut self, e: &Expr) -> Result<String, Unsupported> {
        match e {
            Expr::Bool(b, _) => Ok(if *b {
                "true".to_string()
            } else {
                "false".to_string()
            }),
            Expr::Unary {
                op: UnOp::Not,
                operand,
                ..
            } => {
                let c = self.gen_spec_cond(operand)?;
                let r = self.tmp();
                self.emit(&format!("{r} = xor i1 {c}, true"));
                Ok(r)
            }
            Expr::Binary {
                op: op @ (BinOp::And | BinOp::Or),
                lhs,
                rhs,
                ..
            } => {
                let res = self.new_i1_slot();
                let is_and = *op == BinOp::And;
                let l = self.gen_spec_cond(lhs)?;
                let rhs_l = self.label(if is_and { "iand_rhs" } else { "ior_rhs" });
                let short_l = self.label(if is_and { "iand_short" } else { "ior_short" });
                let end_l = self.label("icond_end");
                if is_and {
                    self.emit(&format!("br i1 {l}, label %{rhs_l}, label %{short_l}"));
                } else {
                    self.emit(&format!("br i1 {l}, label %{short_l}, label %{rhs_l}"));
                }
                self.start_block(&rhs_l);
                let r = self.gen_spec_cond(rhs)?;
                self.emit(&format!("store i1 {r}, ptr {res}"));
                self.emit(&format!("br label %{end_l}"));
                self.start_block(&short_l);
                self.emit(&format!(
                    "store i1 {}, ptr {res}",
                    if is_and { "false" } else { "true" }
                ));
                self.emit(&format!("br label %{end_l}"));
                self.start_block(&end_l);
                let t = self.tmp();
                self.emit(&format!("{t} = load i1, ptr {res}"));
                Ok(t)
            }
            Expr::Binary { op, lhs, rhs, .. } => {
                if let Some(pred) = int_cmp_pred(*op) {
                    let a = self.gen_spec_expr(lhs)?;
                    let b = self.gen_spec_expr(rhs)?;
                    let t = self.tmp();
                    self.emit(&format!("{t} = icmp {pred} i64 {a}, {b}"));
                    Ok(t)
                } else {
                    let v = self.gen_spec_expr(e)?;
                    let t = self.tmp();
                    self.emit(&format!("{t} = icmp ne i64 {v}, 0"));
                    Ok(t)
                }
            }
            _ => {
                let v = self.gen_spec_expr(e)?;
                let t = self.tmp();
                self.emit(&format!("{t} = icmp ne i64 {v}, 0"));
                Ok(t)
            }
        }
    }

    fn gen_spec_block(&mut self, block: &Block) -> Result<(), Unsupported> {
        let Block::Stmts(stmts) = block else {
            return Err(Unsupported("raw block in integer function".into()));
        };
        for s in stmts {
            if self.terminated {
                break;
            }
            self.gen_spec_stmt(s)?;
        }
        Ok(())
    }

    fn gen_spec_stmt(&mut self, stmt: &Stmt) -> Result<(), Unsupported> {
        match stmt {
            Stmt::Assign { name, value, .. } => {
                let raw = self.gen_spec_expr(value)?;
                let slot = if let Some(s) = self.fast_vars.get(name).cloned() {
                    s
                } else {
                    let s = self.new_i64_slot();
                    self.fast_vars.insert(name.clone(), s.clone());
                    s
                };
                self.emit(&format!("store i64 {raw}, ptr {slot}"));
            }
            Stmt::Expr(e) => {
                let _ = self.gen_spec_expr(e)?;
            }
            Stmt::Return { value: Some(e) } => {
                let raw = self.gen_spec_expr(e)?;
                self.emit(&format!("ret i64 {raw}"));
                self.terminated = true;
            }
            Stmt::Return { value: None } => {
                return Err(Unsupported("bare return in integer function".into()));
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
            Stmt::Scope {
                kind: ScopeKind::HighLevel,
                block,
                ..
            } => self.gen_spec_block(block)?,
            Stmt::If {
                cond,
                then,
                else_ifs,
                else_branch,
            } => self.gen_spec_if(cond, then, else_ifs, else_branch)?,
            Stmt::While { cond, body } => self.gen_spec_while(cond, body)?,
            Stmt::For {
                var,
                start,
                end,
                inclusive,
                step,
                body,
            } => self.gen_spec_for(var, start, end, *inclusive, step, body)?,
            _ => {
                return Err(Unsupported(
                    "statement cannot be integer-specialized".into(),
                ))
            }
        }
        Ok(())
    }

    fn gen_spec_if(
        &mut self,
        cond: &Expr,
        then: &Block,
        else_ifs: &[(Expr, Block)],
        else_branch: &Option<Block>,
    ) -> Result<(), Unsupported> {
        let end = self.label("iifend");
        let c = self.gen_spec_cond(cond)?;
        let then_l = self.label("iifthen");
        let mut else_l = self.label("iifelse");
        self.emit(&format!("br i1 {c}, label %{then_l}, label %{else_l}"));
        self.start_block(&then_l);
        self.gen_spec_block(then)?;
        if !self.terminated {
            self.emit(&format!("br label %{end}"));
        }
        for (ec, eb) in else_ifs {
            self.start_block(&else_l);
            let c2 = self.gen_spec_cond(ec)?;
            let t2 = self.label("iielif");
            let e2 = self.label("iifelse");
            self.emit(&format!("br i1 {c2}, label %{t2}, label %{e2}"));
            self.start_block(&t2);
            self.gen_spec_block(eb)?;
            if !self.terminated {
                self.emit(&format!("br label %{end}"));
            }
            else_l = e2;
        }
        if let Some(eb) = else_branch {
            self.start_block(&else_l);
            self.gen_spec_block(eb)?;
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

    fn gen_spec_while(&mut self, cond: &Expr, body: &Block) -> Result<(), Unsupported> {
        let cond_l = self.label("iwcond");
        let body_l = self.label("iwbody");
        let end_l = self.label("iwend");
        self.emit(&format!("br label %{cond_l}"));
        self.start_block(&cond_l);
        let c = self.gen_spec_cond(cond)?;
        self.emit(&format!("br i1 {c}, label %{body_l}, label %{end_l}"));
        self.start_block(&body_l);
        self.loops.push(LoopCtx {
            break_label: end_l.clone(),
            continue_label: cond_l.clone(),
        });
        self.gen_spec_block(body)?;
        self.loops.pop();
        if !self.terminated {
            self.emit(&format!("br label %{cond_l}"));
        }
        self.start_block(&end_l);
        Ok(())
    }

    fn gen_spec_for(
        &mut self,
        var: &str,
        start: &Expr,
        end: &Expr,
        inclusive: bool,
        step: &Expr,
        body: &Block,
    ) -> Result<(), Unsupported> {
        let sv = self.gen_spec_expr(start)?;
        let ev = self.gen_spec_expr(end)?;
        let stv = self.gen_spec_expr(step)?;
        self.emit(&format!("call void @zero_check_step(i64 {stv})"));
        let li = self.new_i64_slot();
        self.emit(&format!("store i64 {sv}, ptr {li}"));
        let var_slot = self.new_i64_slot();
        self.fast_vars.insert(var.to_string(), var_slot.clone());

        let cond_l = self.label("ifcond");
        let body_l = self.label("ifbody");
        let inc_l = self.label("ifinc");
        let end_l = self.label("ifend");
        self.emit(&format!("br label %{cond_l}"));

        self.start_block(&cond_l);
        let cur = self.tmp();
        self.emit(&format!("{cur} = load i64, ptr {li}"));
        let cb = self.emit_for_cond(&cur, &ev, &stv, inclusive);
        self.emit(&format!("br i1 {cb}, label %{body_l}, label %{end_l}"));

        self.start_block(&body_l);
        self.emit(&format!("store i64 {cur}, ptr {var_slot}"));
        self.loops.push(LoopCtx {
            break_label: end_l.clone(),
            continue_label: inc_l.clone(),
        });
        self.gen_spec_block(body)?;
        self.loops.pop();
        if !self.terminated {
            self.emit(&format!("br label %{inc_l}"));
        }

        self.start_block(&inc_l);
        self.emit_checked_inc(&li, &stv, &cond_l, &end_l);

        self.start_block(&end_l);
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
            self.emit("call void @zero_set_args(i32 %argc, ptr %argv)");
            for s in &tops {
                self.gen_stmt(s)?;
            }
            if !self.terminated {
                self.emit("ret i32 0");
            }
            self.scopes.pop();
            self.end_fn("define i32 @main(i32 %argc, ptr %argv) {");
            return Ok(());
        }
        match self.defs.get("main") {
            Some(0) => {
                self.begin_fn();
                self.emit("call void @zero_set_args(i32 %argc, ptr %argv)");
                let r = self.tmp();
                self.emit(&format!("{r} = call ptr @zv_main()"));
                self.emit("ret i32 0");
                self.end_fn("define i32 @main(i32 %argc, ptr %argv) {");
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
                if let Some(slot) = self.fast_vars.get(name).cloned() {
                    // Planned fast-loop assignments are always integer-valued.
                    let raw = self.gen_int_expr_unchecked(value);
                    self.emit(&format!("store i64 {raw}, ptr {slot}"));
                } else {
                    let v = self.gen_expr(value)?;
                    if let Some(slot) = self.lookup(name) {
                        self.emit(&format!("store ptr {v}, ptr {slot}"));
                    } else {
                        let slot = self.declare_var(name);
                        self.emit(&format!("store ptr {v}, ptr {slot}"));
                    }
                }
            }
            Stmt::ListDecl { name, .. } => {
                if self.fast_vars.contains_key(name) {
                    return Err(Unsupported("list declaration in integer fast loop".into()));
                }
                let v = self.tmp();
                self.emit(&format!("{v} = call ptr @zero_list_new()"));
                if let Some(slot) = self.lookup(name) {
                    self.emit(&format!("store ptr {v}, ptr {slot}"));
                } else {
                    let slot = self.declare_var(name);
                    self.emit(&format!("store ptr {v}, ptr {slot}"));
                }
            }
            Stmt::IndexAssign {
                target, op, value, ..
            } => {
                self.gen_index_assign(target, *op, value)?;
            }
            Stmt::Expr(e) => {
                if !self.fast_vars.is_empty() && self.int_expr_ok(e) {
                    // Pure integer arithmetic as a statement has no observable
                    // result; skip the box.
                    let _ = self.gen_int_expr_unchecked(e);
                } else {
                    let _ = self.gen_expr(e)?;
                }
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

    /// Emit `x[i][j] = value` (and `+=`/`-=`/`*=`) with automatic list
    /// extension and automatic creation of missing intermediate lists.
    fn gen_index_assign(
        &mut self,
        target: &Expr,
        op: Option<BinOp>,
        value: &Expr,
    ) -> Result<(), Unsupported> {
        if !self.fast_vars.is_empty() {
            return Err(Unsupported("list assignment in integer fast loop".into()));
        }
        let mut indices = Vec::new();
        let Some(root) = flatten_index(target, &mut indices) else {
            return Err(Unsupported(
                "indexed assignment target must start with a variable".into(),
            ));
        };
        if indices.is_empty() {
            return Err(Unsupported("assignment target is not a list index".into()));
        }
        let Some(root_slot) = self.lookup(root) else {
            return Err(Unsupported(format!("unknown variable '{root}'")));
        };
        let mut cur = self.tmp();
        self.emit(&format!("{cur} = load ptr, ptr {root_slot}"));
        let last = indices.len() - 1;
        for (pos, index_expr) in indices.iter().enumerate() {
            let idx = self.gen_expr(index_expr)?;
            if pos < last {
                let child = self.tmp();
                self.emit(&format!(
                    "{child} = call ptr @zero_list_child(ptr {cur}, ptr {idx})"
                ));
                cur = child;
            } else if let Some(op) = op {
                let old = self.tmp();
                self.emit(&format!(
                    "{old} = call ptr @zero_list_get(ptr {cur}, ptr {idx})"
                ));
                let rhs = self.gen_expr(value)?;
                let sym = match op {
                    BinOp::Add => "zero_add",
                    BinOp::Sub => "zero_sub",
                    BinOp::Mul => "zero_mul",
                    _ => {
                        return Err(Unsupported(
                            "unsupported compound assignment operator".into(),
                        ))
                    }
                };
                let new_value = self.tmp();
                self.emit(&format!(
                    "{new_value} = call ptr @{sym}(ptr {old}, ptr {rhs})"
                ));
                self.emit(&format!(
                    "call ptr @zero_list_set(ptr {cur}, ptr {idx}, ptr {new_value})"
                ));
            } else {
                let rhs = self.gen_expr(value)?;
                self.emit(&format!(
                    "call ptr @zero_list_set(ptr {cur}, ptr {idx}, ptr {rhs})"
                ));
            }
        }
        Ok(())
    }

    /// Load the ZVal tag (i32 at offset 0).
    fn zval_tag(&mut self, v: &str) -> String {
        let t = self.tmp();
        self.emit(&format!("{t} = load i32, ptr {v}"));
        t
    }

    /// Load the i64 payload of an int ZVal (union at offset 8).
    fn zval_i64(&mut self, v: &str) -> String {
        let p = self.tmp();
        self.emit(&format!("{p} = getelementptr inbounds i8, ptr {v}, i64 8"));
        let r = self.tmp();
        self.emit(&format!("{r} = load i64, ptr {p}"));
        r
    }

    /// Inline truthiness with fast paths for int / bool ZVals; other types
    /// fall back to the runtime.
    fn truthy_of(&mut self, v: &str) -> String {
        let tag = self.zval_tag(v);
        let is_int = self.tmp();
        self.emit(&format!("{is_int} = icmp eq i32 {tag}, 1"));
        let int_l = self.label("tr_int");
        let chk_l = self.label("tr_chk");
        let bool_l = self.label("tr_bool");
        let slow_l = self.label("tr_slow");
        let end_l = self.label("tr_end");
        self.emit(&format!("br i1 {is_int}, label %{int_l}, label %{chk_l}"));

        self.start_block(&int_l);
        let iv = self.zval_i64(v);
        let ib = self.tmp();
        self.emit(&format!("{ib} = icmp ne i64 {iv}, 0"));
        self.emit(&format!("br label %{end_l}"));

        self.start_block(&chk_l);
        let is_bool = self.tmp();
        self.emit(&format!("{is_bool} = icmp eq i32 {tag}, 3"));
        self.emit(&format!(
            "br i1 {is_bool}, label %{bool_l}, label %{slow_l}"
        ));

        self.start_block(&bool_l);
        let bp = self.tmp();
        self.emit(&format!("{bp} = getelementptr inbounds i8, ptr {v}, i64 8"));
        let bv = self.tmp();
        self.emit(&format!("{bv} = load i32, ptr {bp}"));
        let bb = self.tmp();
        self.emit(&format!("{bb} = icmp ne i32 {bv}, 0"));
        self.emit(&format!("br label %{end_l}"));

        self.start_block(&slow_l);
        let st = self.tmp();
        self.emit(&format!("{st} = call i32 @zero_truthy(ptr {v})"));
        let sb = self.tmp();
        self.emit(&format!("{sb} = icmp ne i32 {st}, 0"));
        self.emit(&format!("br label %{end_l}"));

        self.start_block(&end_l);
        let res = self.tmp();
        self.emit(&format!(
            "{res} = phi i1 [ {ib}, %{int_l} ], [ {bb}, %{bool_l} ], [ {sb}, %{slow_l} ]"
        ));
        res
    }

    /// True when `e` is an integer expression whose identifiers are all
    /// currently unboxed in the active fast loop.
    fn int_expr_ok(&self, e: &Expr) -> bool {
        match e {
            Expr::Int(..) => true,
            Expr::Ident(n, _) => self.fast_vars.contains_key(n),
            Expr::Unary {
                op: UnOp::Neg,
                operand,
                ..
            } => self.int_expr_ok(operand),
            Expr::Binary {
                op: BinOp::Add | BinOp::Sub | BinOp::Mul,
                lhs,
                rhs,
                ..
            } => self.int_expr_ok(lhs) && self.int_expr_ok(rhs),
            _ => false,
        }
    }

    /// Emit the raw i64 value of an expression for which `int_expr_ok` is true.
    fn gen_int_expr_unchecked(&mut self, e: &Expr) -> String {
        match e {
            Expr::Int(n, _) => n.to_string(),
            Expr::Ident(n, _) => {
                let slot = self.fast_vars.get(n).expect("fast var").clone();
                let t = self.tmp();
                self.emit(&format!("{t} = load i64, ptr {slot}"));
                t
            }
            Expr::Unary {
                op: UnOp::Neg,
                operand,
                ..
            } => {
                let v = self.gen_int_expr_unchecked(operand);
                let t = self.tmp();
                self.emit(&format!("{t} = sub i64 0, {v}"));
                t
            }
            Expr::Binary { op, lhs, rhs, .. } => {
                let a = self.gen_int_expr_unchecked(lhs);
                let b = self.gen_int_expr_unchecked(rhs);
                let ins = match op {
                    BinOp::Add => "add",
                    BinOp::Sub => "sub",
                    BinOp::Mul => "mul",
                    _ => unreachable!(),
                };
                let t = self.tmp();
                self.emit(&format!("{t} = {ins} i64 {a}, {b}"));
                t
            }
            _ => unreachable!(),
        }
    }

    /// True when a condition can be evaluated directly as an i1 without
    /// touching ZVal pointers.
    fn cond_raw_ok(&self, e: &Expr) -> bool {
        match e {
            Expr::Bool(..) => true,
            Expr::Unary {
                op: UnOp::Not,
                operand,
                ..
            } => self.cond_raw_ok(operand),
            Expr::Binary { op, lhs, rhs, .. } => {
                if int_cmp_pred(*op).is_some() {
                    self.int_expr_ok(lhs) && self.int_expr_ok(rhs)
                } else if matches!(op, BinOp::And | BinOp::Or) {
                    self.cond_raw_ok(lhs) && self.cond_raw_ok(rhs)
                } else {
                    false
                }
            }
            _ => self.int_expr_ok(e),
        }
    }

    /// Emit an i1 for a condition for which `cond_raw_ok` is true. All allowed
    /// operators are pure, so `and` / `or` can be combined without short-circuit
    /// blocks.
    fn gen_cond_raw(&mut self, e: &Expr) -> String {
        match e {
            Expr::Bool(b, _) => {
                if *b {
                    "true".to_string()
                } else {
                    "false".to_string()
                }
            }
            Expr::Unary {
                op: UnOp::Not,
                operand,
                ..
            } => {
                let c = self.gen_cond_raw(operand);
                let r = self.tmp();
                self.emit(&format!("{r} = xor i1 {c}, true"));
                r
            }
            Expr::Binary { op, lhs, rhs, .. } => {
                if let Some(pred) = int_cmp_pred(*op) {
                    let a = self.gen_int_expr_unchecked(lhs);
                    let b = self.gen_int_expr_unchecked(rhs);
                    let c = self.tmp();
                    self.emit(&format!("{c} = icmp {pred} i64 {a}, {b}"));
                    c
                } else {
                    let a = self.gen_cond_raw(lhs);
                    let b = self.gen_cond_raw(rhs);
                    let ins = if *op == BinOp::And { "and" } else { "or" };
                    let r = self.tmp();
                    self.emit(&format!("{r} = {ins} i1 {a}, {b}"));
                    r
                }
            }
            _ => {
                let v = self.gen_int_expr_unchecked(e);
                let c = self.tmp();
                self.emit(&format!("{c} = icmp ne i64 {v}, 0"));
                c
            }
        }
    }

    fn cond_i1(&mut self, e: &Expr) -> Result<String, Unsupported> {
        if !self.fast_vars.is_empty() && self.cond_raw_ok(e) {
            return Ok(self.gen_cond_raw(e));
        }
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
        let c = self.cond_i1(cond)?;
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
            let c2 = self.cond_i1(ec)?;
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
        let c = self.cond_i1(cond)?;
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

    /// Emit the shared range-loop condition for an i64 induction variable and
    /// return the resulting i1 register. Inclusive bounds avoid `end + 1`
    /// overflow by selecting `<=` / `>=` directly.
    fn emit_for_cond(&mut self, cur: &str, end: &str, sti: &str, inclusive: bool) -> String {
        let ge0 = self.tmp();
        self.emit(&format!("{ge0} = icmp sgt i64 {sti}, -1"));
        let lt = self.tmp();
        let pos_pred = if inclusive { "sle" } else { "slt" };
        self.emit(&format!("{lt} = icmp {pos_pred} i64 {cur}, {end}"));
        let p1 = self.tmp();
        self.emit(&format!("{p1} = and i1 {ge0}, {lt}"));
        let neg = self.tmp();
        self.emit(&format!("{neg} = icmp slt i64 {sti}, 0"));
        let gt = self.tmp();
        let neg_pred = if inclusive { "sge" } else { "sgt" };
        self.emit(&format!("{gt} = icmp {neg_pred} i64 {cur}, {end}"));
        let p2 = self.tmp();
        self.emit(&format!("{p2} = and i1 {neg}, {gt}"));
        let cb = self.tmp();
        self.emit(&format!("{cb} = or i1 {p1}, {p2}"));
        cb
    }

    /// Advance an induction slot with checked signed addition; overflowing
    /// ranges terminate at `exit_l` instead of wrapping into an endless loop.
    fn emit_checked_inc(&mut self, li: &str, step: &str, cond_l: &str, exit_l: &str) {
        let cur = self.tmp();
        self.emit(&format!("{cur} = load i64, ptr {li}"));
        let pair = self.tmp();
        self.emit(&format!(
            "{pair} = call {{ i64, i1 }} @llvm.sadd.with.overflow.i64(i64 {cur}, i64 {step})"
        ));
        let next = self.tmp();
        self.emit(&format!("{next} = extractvalue {{ i64, i1 }} {pair}, 0"));
        let overflow = self.tmp();
        self.emit(&format!(
            "{overflow} = extractvalue {{ i64, i1 }} {pair}, 1"
        ));
        self.emit(&format!("store i64 {next}, ptr {li}"));
        self.emit(&format!(
            "br i1 {overflow}, label %{exit_l}, label %{cond_l}"
        ));
    }

    /// Combine check registers with `and i1`; an empty list means always true.
    fn and_all(&mut self, checks: Vec<String>) -> String {
        match checks.split_first() {
            None => "true".to_string(),
            Some((first, rest)) => {
                let mut acc = first.clone();
                for c in rest {
                    let t = self.tmp();
                    self.emit(&format!("{t} = and i1 {acc}, {c}"));
                    acc = t;
                }
                acc
            }
        }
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
        self.emit(&format!("call void @zero_check_step(i64 {sti})"));

        // Nested loops stay on the boxed path; the outer fast loop already
        // unboxes every variable it can and one fast loop per body keeps
        // shadowing simple.
        let plan = if self.fast_vars.is_empty() {
            self.plan_fast_for(var, body)
        } else {
            None
        };

        if let Some(plan) = plan {
            self.gen_for_fast(var, &si, &ei, &sti, inclusive, body, plan)
        } else {
            let end_l = self.label("fend");
            self.gen_for_generic(var, &si, &ei, &sti, inclusive, body, &end_l)?;
            self.start_block(&end_l);
            Ok(())
        }
    }

    /// Find the variables that can stay unboxed for a `for` loop. The plan is
    /// conservative: only straight-line integer arithmetic with `+`, `-`, `*`
    /// and unary `-` is accepted, every assignment to an unboxed variable must
    /// stay integer-valued, and any shadowing declaration disables that name.
    fn plan_fast_for(&self, loop_var: &str, body: &Block) -> Option<FastForPlan> {
        let Block::Stmts(_) = body else {
            return None;
        };
        let mut scan = ForScan {
            assignments: Vec::new(),
            inner_decls: HashSet::new(),
            idents: HashSet::new(),
            has_list: false,
        };
        scan_block_for(body, &mut scan);
        if scan.has_list {
            return None;
        }

        let loop_ok = !scan.inner_decls.contains(loop_var);
        let outer_ok = |n: &str| -> bool {
            n != loop_var && self.lookup(n).is_some() && !scan.inner_decls.contains(n)
        };
        let binding_ok = |n: &str| -> bool { (loop_ok && n == loop_var) || outer_ok(n) };

        let mut set: HashSet<String> = HashSet::new();
        for (target, rhs) in &scan.assignments {
            if !binding_ok(target) {
                continue;
            }
            let mut leaves = Vec::new();
            if !int_expr_leaves(rhs, &mut leaves) || !leaves.iter().all(|n| binding_ok(n)) {
                continue;
            }
            set.insert(target.clone());
            for leaf in leaves {
                set.insert(leaf);
            }
        }

        loop {
            let mut changed = false;
            for v in set.clone() {
                let keep = if v == loop_var {
                    loop_ok && !scan.assignments.iter().any(|(t, _)| t == &v)
                } else if !outer_ok(&v) {
                    false
                } else {
                    scan.assignments.iter().all(|(t, rhs)| {
                        if t != &v {
                            return true;
                        }
                        let mut leaves = Vec::new();
                        int_expr_leaves(rhs, &mut leaves)
                            && leaves.iter().all(|leaf| set.contains(leaf))
                    })
                };
                if !keep {
                    set.remove(&v);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }

        if set.is_empty() {
            return None;
        }

        let loop_var_fast = set.contains(loop_var);
        let mut unboxed: Vec<String> = set.iter().cloned().collect();
        unboxed.sort();
        let mut guard: Vec<String> = set
            .iter()
            .filter(|n| n.as_str() != loop_var)
            .cloned()
            .collect();
        guard.sort();
        let mut writeback: Vec<String> = set
            .iter()
            .filter(|n| *n != loop_var && scan.assignments.iter().any(|(t, _)| t == *n))
            .cloned()
            .collect();
        writeback.sort();
        Some(FastForPlan {
            unboxed,
            guard,
            writeback,
            loop_var_fast,
            mention_loop_var: scan.idents.contains(loop_var),
        })
    }

    /// Emit the boxed `for` loop. `end_target` receives both the normal exit
    /// and `break`.
    fn gen_for_generic(
        &mut self,
        var: &str,
        si: &str,
        end: &str,
        sti: &str,
        inclusive: bool,
        body: &Block,
        end_target: &str,
    ) -> Result<(), Unsupported> {
        let li = self.new_i64_slot();
        self.emit(&format!("store i64 {si}, ptr {li}"));

        let cond_l = self.label("fcond");
        let body_l = self.label("fbody");
        let inc_l = self.label("finc");
        self.emit(&format!("br label %{cond_l}"));

        self.start_block(&cond_l);
        let cur = self.tmp();
        self.emit(&format!("{cur} = load i64, ptr {li}"));
        let cb = self.emit_for_cond(&cur, end, sti, inclusive);
        self.emit(&format!("br i1 {cb}, label %{body_l}, label %{end_target}"));

        self.start_block(&body_l);
        self.loops.push(LoopCtx {
            break_label: end_target.to_string(),
            continue_label: inc_l.clone(),
        });
        self.scopes.push(HashMap::new());
        let slot = self.declare_var(var);
        if block_mentions(body, var) {
            let vz = self.tmp();
            self.emit(&format!("{vz} = call ptr @zero_int(i64 {cur})"));
            self.emit(&format!("store ptr {vz}, ptr {slot}"));
        }
        let res = self.gen_block(body);
        self.scopes.pop();
        self.loops.pop();
        res?;
        if !self.terminated {
            self.emit(&format!("br label %{inc_l}"));
        }

        self.start_block(&inc_l);
        self.emit_checked_inc(&li, sti, &cond_l, end_target);
        Ok(())
    }

    /// Emit a guarded numeric fast loop followed by the generic fallback.
    fn gen_for_fast(
        &mut self,
        var: &str,
        si: &str,
        end: &str,
        sti: &str,
        inclusive: bool,
        body: &Block,
        plan: FastForPlan,
    ) -> Result<(), Unsupported> {
        let ok_l = self.label("ffastok");
        let gen_l = self.label("fgen");
        let cond_l = self.label("ffcond");
        let body_l = self.label("ffbody");
        let inc_l = self.label("ffinc");
        let break_l = self.label("ffbreak");
        let end_l = self.label("ffend");

        let mut checks: Vec<String> = Vec::new();
        for name in &plan.guard {
            let zslot = self.lookup(name).expect("guarded variable must exist");
            let p = self.tmp();
            self.emit(&format!("{p} = load ptr, ptr {zslot}"));
            let tag = self.tmp();
            self.emit(&format!("{tag} = load i32, ptr {p}"));
            let is_int = self.tmp();
            self.emit(&format!("{is_int} = icmp eq i32 {tag}, 1"));
            checks.push(is_int);
        }
        let guard_ok = self.and_all(checks);
        self.emit(&format!("br i1 {guard_ok}, label %{ok_l}, label %{gen_l}"));

        self.start_block(&ok_l);
        let li = self.new_i64_slot();
        self.emit(&format!("store i64 {si}, ptr {li}"));

        let mut fast_vars: HashMap<String, String> = HashMap::new();
        let mut raw_slots: HashMap<String, String> = HashMap::new();
        for name in &plan.unboxed {
            let rslot = self.new_i64_slot();
            fast_vars.insert(name.clone(), rslot.clone());
            raw_slots.insert(name.clone(), rslot.clone());
            if name != var {
                let zslot = self.lookup(name).expect("outer variable must exist");
                let p = self.tmp();
                self.emit(&format!("{p} = load ptr, ptr {zslot}"));
                let off = self.tmp();
                self.emit(&format!(
                    "{off} = getelementptr inbounds i8, ptr {p}, i64 8"
                ));
                let v = self.tmp();
                self.emit(&format!("{v} = load i64, ptr {off}"));
                self.emit(&format!("store i64 {v}, ptr {rslot}"));
            }
        }
        self.emit(&format!("br label %{cond_l}"));

        self.start_block(&cond_l);
        let cur = self.tmp();
        self.emit(&format!("{cur} = load i64, ptr {li}"));
        let cb = self.emit_for_cond(&cur, end, sti, inclusive);
        self.emit(&format!("br i1 {cb}, label %{body_l}, label %{break_l}"));

        self.start_block(&body_l);
        if let Some(vslot) = fast_vars.get(var).cloned() {
            self.emit(&format!("store i64 {cur}, ptr {vslot}"));
        }
        let saved_fast = std::mem::replace(&mut self.fast_vars, fast_vars);
        self.loops.push(LoopCtx {
            break_label: break_l.clone(),
            continue_label: inc_l.clone(),
        });
        self.scopes.push(HashMap::new());
        let slot = self.declare_var(var);
        if !plan.loop_var_fast && plan.mention_loop_var {
            let vz = self.tmp();
            self.emit(&format!("{vz} = call ptr @zero_int(i64 {cur})"));
            self.emit(&format!("store ptr {vz}, ptr {slot}"));
        }
        let body_res = self.gen_block(body);
        self.scopes.pop();
        self.loops.pop();
        self.fast_vars = saved_fast;
        body_res?;
        if !self.terminated {
            self.emit(&format!("br label %{inc_l}"));
        }

        self.start_block(&inc_l);
        self.emit_checked_inc(&li, sti, &cond_l, &break_l);

        self.start_block(&break_l);
        for name in &plan.writeback {
            let rslot = raw_slots.get(name).expect("raw slot").clone();
            let raw = self.tmp();
            self.emit(&format!("{raw} = load i64, ptr {rslot}"));
            let zv = self.tmp();
            self.emit(&format!("{zv} = call ptr @zero_int(i64 {raw})"));
            let zslot = self.lookup(name).expect("outer variable must exist");
            self.emit(&format!("store ptr {zv}, ptr {zslot}"));
        }
        self.emit(&format!("br label %{end_l}"));

        self.start_block(&gen_l);
        self.gen_for_generic(var, si, end, sti, inclusive, body, &end_l)?;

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
        if !self.fast_vars.is_empty() {
            if self.int_expr_ok(e) {
                let raw = self.gen_int_expr_unchecked(e);
                let t = self.tmp();
                self.emit(&format!("{t} = call ptr @zero_int(i64 {raw})"));
                return Ok(t);
            }
            if let Expr::Binary { op, lhs, rhs, .. } = e {
                if let Some(pred) = int_cmp_pred(*op) {
                    if self.int_expr_ok(lhs) && self.int_expr_ok(rhs) {
                        let a = self.gen_int_expr_unchecked(lhs);
                        let b = self.gen_int_expr_unchecked(rhs);
                        let c = self.tmp();
                        self.emit(&format!("{c} = icmp {pred} i64 {a}, {b}"));
                        let ci = self.tmp();
                        self.emit(&format!("{ci} = zext i1 {c} to i32"));
                        let z = self.tmp();
                        self.emit(&format!("{z} = call ptr @zero_bool(i32 {ci})"));
                        return Ok(z);
                    }
                }
            }
        }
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
            Expr::Index { base, index, .. } => {
                let list = self.gen_expr(base)?;
                let idx = self.gen_expr(index)?;
                let t = self.tmp();
                self.emit(&format!(
                    "{t} = call ptr @zero_list_get(ptr {list}, ptr {idx})"
                ));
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
            BinOp::Add
            | BinOp::Sub
            | BinOp::Mul
            | BinOp::Eq
            | BinOp::Ne
            | BinOp::Lt
            | BinOp::Le
            | BinOp::Gt
            | BinOp::Ge => self.gen_checked_binop(op, lhs, rhs),
            BinOp::Div => {
                let a = self.gen_expr(lhs)?;
                let b = self.gen_expr(rhs)?;
                let t = self.tmp();
                self.emit(&format!("{t} = call ptr @zero_div(ptr {a}, ptr {b})"));
                Ok(t)
            }
            BinOp::Rem => {
                let a = self.gen_expr(lhs)?;
                let b = self.gen_expr(rhs)?;
                let t = self.tmp();
                self.emit(&format!("{t} = call ptr @zero_rem(ptr {a}, ptr {b})"));
                Ok(t)
            }
        }
    }

    /// Generate an arithmetic / comparison op with an inline fast path:
    /// when both operands are Int ZVals, operate on their raw i64 payloads;
    /// otherwise fall back to the C runtime.
    fn gen_checked_binop(
        &mut self,
        op: BinOp,
        lhs: &Expr,
        rhs: &Expr,
    ) -> Result<String, Unsupported> {
        let a = self.gen_expr(lhs)?;
        let b = self.gen_expr(rhs)?;
        let ta = self.zval_tag(&a);
        let tb = self.zval_tag(&b);
        let ai = self.tmp();
        self.emit(&format!("{ai} = icmp eq i32 {ta}, 1"));
        let bi = self.tmp();
        self.emit(&format!("{bi} = icmp eq i32 {tb}, 1"));
        let both = self.tmp();
        self.emit(&format!("{both} = and i1 {ai}, {bi}"));
        let fast_l = self.label("ipl_fast");
        let slow_l = self.label("ipl_slow");
        let end_l = self.label("ipl_end");
        self.emit(&format!("br i1 {both}, label %{fast_l}, label %{slow_l}"));

        self.start_block(&fast_l);
        let va = self.zval_i64(&a);
        let vb = self.zval_i64(&b);
        let fast_res = match op {
            BinOp::Add | BinOp::Sub | BinOp::Mul => {
                let r = self.tmp();
                let ins = match op {
                    BinOp::Add => "add",
                    BinOp::Sub => "sub",
                    _ => "mul",
                };
                self.emit(&format!("{r} = {ins} i64 {va}, {vb}"));
                let z = self.tmp();
                self.emit(&format!("{z} = call ptr @zero_int(i64 {r})"));
                z
            }
            _ => {
                let icmp = match op {
                    BinOp::Eq => "eq",
                    BinOp::Ne => "ne",
                    BinOp::Lt => "slt",
                    BinOp::Le => "sle",
                    BinOp::Gt => "sgt",
                    _ => "sge",
                };
                let c = self.tmp();
                self.emit(&format!("{c} = icmp {icmp} i64 {va}, {vb}"));
                let ci = self.tmp();
                self.emit(&format!("{ci} = zext i1 {c} to i32"));
                let z = self.tmp();
                self.emit(&format!("{z} = call ptr @zero_bool(i32 {ci})"));
                z
            }
        };
        self.emit(&format!("br label %{end_l}"));

        self.start_block(&slow_l);
        let f = match op {
            BinOp::Add => "zero_add",
            BinOp::Sub => "zero_sub",
            BinOp::Mul => "zero_mul",
            BinOp::Eq => "zero_eq",
            BinOp::Ne => "zero_ne",
            BinOp::Lt => "zero_lt",
            BinOp::Le => "zero_le",
            BinOp::Gt => "zero_gt",
            _ => "zero_ge",
        };
        let slow_res = self.tmp();
        self.emit(&format!("{slow_res} = call ptr @{f}(ptr {a}, ptr {b})"));
        self.emit(&format!("br label %{end_l}"));

        self.start_block(&end_l);
        let res = self.tmp();
        self.emit(&format!(
            "{res} = phi ptr [ {fast_res}, %{fast_l} ], [ {slow_res}, %{slow_l} ]"
        ));
        Ok(res)
    }

    fn gen_logic(&mut self, is_and: bool, lhs: &Expr, rhs: &Expr) -> Result<String, Unsupported> {
        // The right-hand side may itself emit branches (comparisons / nested
        // logic), so merge the two paths through an alloca instead of naming
        // the entry label in a phi node.
        let res_slot = self.new_slot();
        let l = self.gen_expr(lhs)?;
        let lc = self.truthy_of(&l);
        let rhs_l = self.label(if is_and { "and_rhs" } else { "or_rhs" });
        let short_l = self.label(if is_and { "and_short" } else { "or_short" });
        let end_l = self.label("logic_end");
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
        self.emit(&format!("store ptr {rb}, ptr {res_slot}"));
        self.emit(&format!("br label %{end_l}"));
        self.start_block(&short_l);
        let sb = self.tmp();
        self.emit(&format!(
            "{sb} = call ptr @zero_bool(i32 {})",
            if is_and { 0 } else { 1 }
        ));
        self.emit(&format!("store ptr {sb}, ptr {res_slot}"));
        self.emit(&format!("br label %{end_l}"));
        self.start_block(&end_l);
        let res = self.tmp();
        self.emit(&format!("{res} = load ptr, ptr {res_slot}"));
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
            "sort" | "listLen" | "listPop" => {
                if args.len() != 1 {
                    return Err(Unsupported(format!("{callee} takes exactly 1 argument")));
                }
                let list = self.gen_expr(&args[0])?;
                let sym = match callee {
                    "sort" => "zero_list_sort",
                    "listLen" => "zero_list_len",
                    _ => "zero_list_pop",
                };
                let t = self.tmp();
                self.emit(&format!("{t} = call ptr @{sym}(ptr {list})"));
                return Ok(t);
            }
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
                vals.push(self.gen_expr(a)?);
            }
            if self.int_specs.contains(callee) {
                if vals.is_empty() {
                    let r = self.tmp();
                    self.emit(&format!(
                        "{r} = call i64 {}()",
                        user_symbol(callee, "__i64")
                    ));
                    let t = self.tmp();
                    self.emit(&format!("{t} = call ptr @zero_int(i64 {r})"));
                    return Ok(t);
                }
                let mut checks = Vec::with_capacity(vals.len());
                for v in &vals {
                    let tag = self.tmp();
                    self.emit(&format!("{tag} = load i32, ptr {v}"));
                    let is_int = self.tmp();
                    self.emit(&format!("{is_int} = icmp eq i32 {tag}, 1"));
                    checks.push(is_int);
                }
                let guard = self.and_all(checks);
                let spec_l = self.label("ispec");
                let gen_l = self.label("igen");
                let end_l = self.label("iend");
                self.emit(&format!("br i1 {guard}, label %{spec_l}, label %{gen_l}"));

                self.start_block(&spec_l);
                let mut raw_args = Vec::with_capacity(vals.len());
                for v in &vals {
                    let off = self.tmp();
                    self.emit(&format!(
                        "{off} = getelementptr inbounds i8, ptr {v}, i64 8"
                    ));
                    let raw = self.tmp();
                    self.emit(&format!("{raw} = load i64, ptr {off}"));
                    raw_args.push(format!("i64 {raw}"));
                }
                let raw_res = self.tmp();
                self.emit(&format!(
                    "{raw_res} = call i64 {}({})",
                    user_symbol(callee, "__i64"),
                    raw_args.join(", ")
                ));
                let boxed_spec = self.tmp();
                self.emit(&format!("{boxed_spec} = call ptr @zero_int(i64 {raw_res})"));
                self.emit(&format!("br label %{end_l}"));

                self.start_block(&gen_l);
                let ptr_args: Vec<String> = vals.iter().map(|v| format!("ptr {v}")).collect();
                let boxed_gen = self.tmp();
                self.emit(&format!(
                    "{boxed_gen} = call ptr {}({})",
                    user_symbol(callee, ""),
                    ptr_args.join(", ")
                ));
                self.emit(&format!("br label %{end_l}"));

                self.start_block(&end_l);
                let res = self.tmp();
                self.emit(&format!(
                    "{res} = phi ptr [ {boxed_spec}, %{spec_l} ], [ {boxed_gen}, %{gen_l} ]"
                ));
                return Ok(res);
            }
            let ptr_args: Vec<String> = vals.iter().map(|v| format!("ptr {v}")).collect();
            let t = self.tmp();
            self.emit(&format!(
                "{t} = call ptr {}({})",
                user_symbol(callee, ""),
                ptr_args.join(", ")
            ));
            return Ok(t);
        }
        if self.loader.boot_imported {
            if let Some(&(_, arity, sym)) = BOOT_FUNCTIONS.iter().find(|(n, _, _)| *n == callee) {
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
                self.emit(&format!("{t} = call ptr @{sym}({})", vals.join(", ")));
                return Ok(t);
            }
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
        assert!(ir.contains("define i32 @main(i32 %argc, ptr %argv)"));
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

    fn run_program(tag: &str, src: &str) -> Option<String> {
        if std::process::Command::new("clang")
            .arg("--version")
            .output()
            .is_err()
        {
            eprintln!("clang not available; skipping end-to-end LLVM test ({tag})");
            return None;
        }
        let ir = gen(src).expect("generate LLVM IR");
        let dir =
            std::env::temp_dir().join(format!("zeroc_llvm_e2e_{}_{}", std::process::id(), tag));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ll = dir.join("prog.ll");
        let rt = dir.join("runtime.c");
        let exe = dir.join(if cfg!(windows) { "prog.exe" } else { "prog" });
        std::fs::write(&ll, &ir).unwrap();
        std::fs::write(&rt, RUNTIME_C).unwrap();
        let gc_flag = if cfg!(all(windows, target_env = "msvc")) {
            "-Wl,/OPT:REF"
        } else if cfg!(target_os = "macos") {
            "-Wl,-dead_strip"
        } else {
            "-Wl,--gc-sections"
        };
        let mut cmd = std::process::Command::new("clang");
        cmd.arg("-O2");
        if !cfg!(target_os = "macos") {
            cmd.arg("-ffunction-sections").arg("-fdata-sections");
        }
        cmd.arg(gc_flag)
            .arg("-Wno-override-module")
            .arg(&ll)
            .arg(&rt)
            .arg("-o")
            .arg(&exe);
        #[cfg(not(windows))]
        cmd.arg("-lm");
        let out = cmd.output().unwrap();
        if !out.status.success() {
            panic!(
                "clang failed for {tag}:\n{}\n--- IR ---\n{ir}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
        let out = std::process::Command::new(&exe)
            .current_dir(&dir)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "program failed for {tag}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8_lossy(&out.stdout)
            .replace("\r\n", "\n")
            .trim()
            .to_string();
        let _ = std::fs::remove_dir_all(&dir);
        Some(stdout)
    }

    #[test]
    fn ir_builds_and_runs_with_clang() {
        if let Some(out) = run_program("basic", "import io\nprint(\"hi {}\\n\", 1 + 2)\n") {
            assert_eq!(out, "hi 3");
        }
    }

    #[test]
    fn emits_fast_loop_and_i64_specialization() {
        let ir = gen(
            "import io\nimport control\nfunc fib(n): {\n    if n < 2:\n        return n\n    return fib(n - 1) + fib(n - 2)\n}\ns = 0\nfor i in 0..5:\n    s = s + i\nprint(\"{}\\n\", fib(s))\n",
        )
        .unwrap();
        assert!(ir.contains("ffastok"));
        assert!(ir.contains("define i64 @zv_fib__i64(i64 %arg0)"));
        assert!(ir.contains("call i64 @zv_fib__i64"));
    }

    #[test]
    fn integer_specialization_preserves_semantics() {
        let src = r#"import io
import control
func add_one(x): {
    return x + 1
}
func fact(n): {
    if n <= 1:
        return 1
    return n * fact(n - 1)
}
func sum_for(n): {
    s = 0
    for i in 0..n:
        s = s + i
    return s
}
func sum_while(n): {
    s = 0
    i = 0
    while i < n:
        s = s + i
        i = i + 1
    return s
}
func skip_two(n): {
    s = 0
    for i in 0..n:
        if i == 2:
            continue
        s = s + i
    return s
}
func even(n): {
    if n == 0:
        return 1
    return odd(n - 1)
}
func odd(n): {
    if n == 0:
        return 0
    return even(n - 1)
}
print("{} {}\n", add_one(4), add_one("4"))
print("{} {}\n", fact(5), add_one(-3))
print("{} {}\n", sum_for(6), sum_while(6))
print("{} {}\n", skip_two(5), even(10))
print("{}\n", odd(10))
"#;
        if let Some(out) = run_program("int_spec", src) {
            assert_eq!(out, "5 41\n120 -2\n15 15\n8 1\n0");
        }
    }

    #[test]
    fn non_integer_functions_are_not_specialized() {
        let ir = gen(
            "import io\nimport control\nfunc maybe(x): {\n    if x > 0:\n        return x\n    return \"neg\"\n}\nprint(\"{}\\n\", maybe(1))\nprint(\"{}\\n\", maybe(-1))\n",
        )
        .unwrap();
        assert!(!ir.contains("@zv_maybe__i64"));
    }

    #[test]
    fn numeric_loop_fast_path_preserves_dynamic_semantics() {
        let src = r#"import io
import control
s = 0
for i in 0..5:
    s = s + i
print("{}\n", s)
t = "x"
for i in 0..3:
    t = t + i
print("{}\n", t)
f = 0.5
for i in 0..3:
    f = f + 1
print("{}\n", f)
k = 10
u = 0
for i in 0..3:
    u = u + k
print("{}\n", u)
p = 0
k = "a"
for i in 0..3:
    p = p + k
print("{}\n", p)
"#;
        if let Some(out) = run_program("loop_mix", src) {
            assert_eq!(out, "10\nx012\n3.5\n30\n0aaa");
        }
    }

    #[test]
    fn fast_loop_control_flow_and_shadowing() {
        let src = r#"import io
import control
s = 0
for i in 0..10:
    if i == 3:
        continue
    if i == 7:
        break
    s = s + i
print("{}\n", s)
r = 0
for i in 0..5:
    i = 1
    r = r + i
print("{}\n", r)
a = 0
for i in 0..3:
    for j in 0..4:
        a = a + j
print("{}\n", a)
b = 0
for i in 0..3:
    for i in 0..2:
        b = b + i
print("{}\n", b)
"#;
        if let Some(out) = run_program("loop_ctrl", src) {
            assert_eq!(out, "18\n5\n18\n3");
        }
    }

    #[test]
    fn boot_runtime_builtins_work_end_to_end() {
        let src = r#"import boot
import io

func main(): {
    items = listNew()
    listPush(items, 7)
    listPush(items, "zero")
    listPush(items, 5)
    last = listPop(items)
    listSet(items, 0, last)
    sb = sbNew()
    sbAppend(sb, listGet(items, 1))
    sbAppend(sb, "-")
    sbAppendInt(sb, listGet(items, 0))
    sbAppend(sb, "-")
    sbAppendInt(sb, listLen(items))
    text = sbFinish(sb)
    writeFile("boot_io.txt", text)
    back = readFile("boot_io.txt")
    print("{} {} {} {} {} {} {}\n", back, charCodeAt("A", 0), chr(66), byteLen("hé"), byteAt("A", 0), strLen("hé"), strSubstr("héllo", 1, 2))
}
"#;
        if let Some(out) = run_program("boot_builtins", src) {
            assert_eq!(out, "zero-5-2 65 B 3 65 2 él");
        }
    }

    #[test]
    fn logic_with_branching_rhs_emits_valid_ir() {
        let src = r#"import io

func check(a, b): {
    return (a > b and a != 0) or (b > a and b != 0)
}

print("{} {} {}\n", check(3, 1), check(1, 3), check(2, 2))
"#;
        if let Some(out) = run_program("logic_branch_rhs", src) {
            assert_eq!(out, "true true false");
        }
    }

    #[test]
    fn boot_maps_strings_and_paths_work_end_to_end() {
        let src = r#"import boot
import io

func main(): {
    m = mapNew()
    mapSet(m, "a", 1)
    mapSet(m, "b", "two")
    mapSet(m, "a", 9)
    before = mapLen(m)
    had = mapHas(m, "b")
    removed = mapDel(m, "b")
    after = mapLen(m)
    sb = sbNew()
    sbAppendInt(sb, mapGet(m, "a"))
    sbAppend(sb, "-")
    sbAppend(sb, mapGet(m, "missing"))
    sbAppend(sb, "-")
    sbAppendInt(sb, before)
    sbAppend(sb, "-")
    sbAppendInt(sb, after)
    sbAppend(sb, "-")
    sbAppend(sb, had)
    sbAppend(sb, "-")
    sbAppend(sb, removed)
    writeFile("exists_probe.txt", "ok")
    print("{} {} {} {} {} {}\n", sbFinish(sb), strContains("hello", "ell"), strStartsWith("hello", "he"), strEndsWith("hello", "lo"), strUpper(strTrim("  hi  ")), pathJoin("a", "b"))
    print("{} {} {} {} {} {} {}\n", strReplace("a-b-c", "-", "+"), strReverse("abc"), strCount("banana", "na"), strRepeat("ab", 2), fileExists("exists_probe.txt"), strLen(currentDir()) > 0, env("__ZERO_MISSING_ENV__") == NULL)
}
"#;
        if let Some(out) = run_program("boot_maps_paths", src) {
            let sep = std::path::MAIN_SEPARATOR;
            let expected = format!(
                "9-nil-2-1-true-true true true true HI a{sep}b\na+b+c cba 2 abab true true true"
            );
            assert_eq!(out, expected);
        }
    }

    #[test]
    fn core_language_features_work_in_llvm_backend() {
        let src = r#"import io
import control

func classify(x): {
    if x < 0:
        return "neg"
    else_if x == 0:
        return "zero"
    else:
        return "pos"
}

func main(): {
    for i in from(0).to(6).step(2):
        print("{} ", i)
    print("\n")
    for j in from(5).to(0).step(-1):
        print("{} ", j)
    print("\n")
    each c in "Zero":
        print("[{}]", c)
    print("\n")
    each k in 3:
        print("{}", k)
    print("\n")
    x = 2
    switch x:
        case 1:
            print("one\n")
        case 2:
            print("two\n")
        default:
            print("other\n")
    print("{} {} {}\n", classify(-1), classify(0), classify(2))
    print("{} {} {}\n", type_to<int>("42"), type_to<string>(3.5), type_to<bool>(0))
    f = 1.5 + 2.25
    print("{} {}\n", f, f > 3)
}
"#;
        if let Some(out) = run_program("core_features", src) {
            assert_eq!(
                out,
                "0 2 4 \n5 4 3 2 1 \n[Z][e][r][o]\n012\ntwo\nneg zero pos\n42 3.5 false\n3.75 true"
            );
        }
    }

    #[test]
    fn unicode_functions_and_range_edges_work() {
        if let Some(out) = run_program(
            "unicode_func",
            "import io\nfunc 函数(): 1\nprint(\"{}\\n\", 函数())\n",
        ) {
            assert_eq!(out, "1");
        }
        if let Some(out) = run_program(
            "inclusive_range",
            "import io\nimport control\nfor i in -2..=-1:\n    print(\"{}\\n\", i)\n",
        ) {
            assert_eq!(out, "-2\n-1");
        }
        if let Some(out) = run_program(
            "overflow_range",
            "import io\nimport control\nfor i in from(9223372036854775800).to(9223372036854775807).step(10):\n    print(\"{}\\n\", i)\n",
        ) {
            assert_eq!(out, "9223372036854775800");
        }
        let dynamic_zero =
            gen("import control\nn = 0\nfor i in from(0).to(3).step(n):\n    x = 1\n").unwrap();
        assert!(dynamic_zero.contains("call void @zero_check_step"));
    }
}
