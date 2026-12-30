//! Deterministic stability/fuzz regression tests for the Rust-hosted compiler.
//! These tests never require network access and use a fixed PRNG seed.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::process::Command;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("zeroc_stability_{}_{}", std::process::id(), name));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn next_u64(state: &mut u64) -> u64 {
    *state = state
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    *state
}

const FRAGMENTS: &[&str] = &[
    "func",
    "fn",
    "main",
    "if",
    "else",
    "else_if",
    "for",
    "in",
    "while",
    "each",
    "switch",
    "case",
    "default",
    "try",
    "catch",
    "return",
    "break",
    "continue",
    "scope",
    "highlevel",
    "lowlevel",
    "import",
    "list",
    "io",
    "control",
    "boot",
    "math",
    "sys",
    "win",
    "network",
    "server",
    "true",
    "false",
    "NULL",
    "type_to",
    "=",
    "==",
    "!=",
    "+",
    "-",
    "*",
    "/",
    "%",
    "+=",
    "-=",
    "*=",
    "<",
    ">",
    "<=",
    ">=",
    "(",
    ")",
    "{",
    "}",
    "[",
    "]",
    ":",
    ",",
    ".",
    "..",
    "..=",
    "->",
    "+<path>",
    "\"",
    "'",
    "\\",
    "\n",
    "\r\n",
    "\t",
    "    ",
    "#",
    "//",
    "/*",
    "*/",
    "0",
    "1",
    "999999999999999999999999999999",
    "3.14",
    "1e999",
    "x",
    "foo",
    "中文",
    "😀",
    "\0",
    "\"a\\q\"",
    "\"unterminated",
    "r#\"{\"#",
    "rem",
    "let",
    ";",
    "@",
    "$",
    "?",
    "|",
    "&",
];

#[test]
fn random_token_soup_never_panics() {
    let mut state = 0x5EED_1234_5678_9ABC_u64;
    for case in 0..30000 {
        let count = (next_u64(&mut state) % 80) as usize;
        let mut src = String::new();
        for _ in 0..count {
            let idx = (next_u64(&mut state) as usize) % FRAGMENTS.len();
            src.push_str(FRAGMENTS[idx]);
            if next_u64(&mut state) % 5 == 0 {
                src.push(' ');
            }
        }
        let result = catch_unwind(AssertUnwindSafe(|| {
            let _ = zeroc_parser::parse(&src, "<fuzz>");
            let _ = zeroc_parser::parse_collect(&src, "<fuzz>");
            let _ = zeroc_fmt::format(&src, "<fuzz>");
        }));
        assert!(
            result.is_ok(),
            "compiler panicked on fuzz case {case}: {src:?}"
        );
    }
}

#[test]
fn pathological_nesting_is_rejected_without_stack_overflow() {
    let cases = [
        format!("x = {}1{}", "(".repeat(2000), ")".repeat(2000)),
        format!("x = {}true", "!".repeat(2000)),
        format!("x = {}", vec!["1"; 10000].join(" + ")),
        format!("x = {}1{}", "f(".repeat(2000), ")".repeat(2000)),
    ];
    for (i, src) in cases.iter().enumerate() {
        let result = catch_unwind(AssertUnwindSafe(|| zeroc_parser::parse(src, "<deep>")));
        assert!(result.is_ok(), "parser panicked on nesting case {i}");
        assert!(
            result.unwrap().is_err(),
            "pathological nesting case {i} must be rejected"
        );
    }

    let mut blocks = String::from("import control\n");
    for i in 1..=500 {
        blocks.push_str(&" ".repeat(i * 4));
        blocks.push_str("if true:\n");
    }
    blocks.push_str(&" ".repeat(501 * 4));
    blocks.push_str("x = 1\n");
    assert!(zeroc_parser::parse(&blocks, "<deep-if>").is_err());

    let mut scopes = "scope highlevel {".repeat(500);
    scopes.push_str("x = 1");
    scopes.push_str(&"}".repeat(500));
    assert!(zeroc_parser::parse(&scopes, "<deep-scope>").is_err());
}

#[test]
fn oversized_and_weird_literals_are_errors_not_crashes() {
    let huge = format!("x = \"{}\"", "a".repeat(zeroc_diag::MAX_SOURCE_BYTES + 16));
    let err = zeroc_parser::parse(&huge, "<huge>").unwrap_err();
    assert!(err.message.contains("too large"), "{}", err.message);

    let digits = format!("x = {}", "9".repeat(100_000));
    assert!(zeroc_parser::parse(&digits, "<digits>").is_err());

    let unterminated = format!("x = \"{}", "a".repeat(100_000));
    assert!(zeroc_parser::parse(&unterminated, "<str>").is_err());

    let raw = format!("scope lowlevel {{ {} ", "/*".repeat(10_000));
    assert!(zeroc_parser::parse(&raw, "<raw>").is_err());

    let nul = "x = 1\0y = 2";
    assert!(zeroc_parser::parse(nul, "<nul>").is_err());

    let many_tokens = "x = 1\n".repeat(40_000);
    let err = zeroc_parser::parse(&many_tokens, "<tokens>").unwrap_err();
    assert!(err.message.contains("too many tokens"), "{}", err.message);

    let mut else_ifs = String::from("import control\nif true:\n    x = 1\n");
    for _ in 0..200 {
        else_ifs.push_str("else_if true:\n    x = 2\n");
    }
    let err = zeroc_parser::parse(&else_ifs, "<elseif>").unwrap_err();
    assert!(err.message.contains("too many else_if"), "{}", err.message);
}

#[test]
fn both_backends_emit_dynamic_step_zero_guard() {
    let dir = temp_dir("stepzero");
    let src = dir.join("main.zero");
    std::fs::write(
        &src,
        "import control\nn = 0\nfor i in from(0).to(3).step(n):\n    x = 1\n",
    )
    .unwrap();
    let ll = dir.join("out.ll");
    let rs = dir.join("out.rs");
    for (mode, out) in [("-llvm", &ll), ("-rust", &rs)] {
        let status = Command::new(env!("CARGO_BIN_EXE_zero"))
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .env(
                "ZERO_STD",
                Path::new(env!("CARGO_MANIFEST_DIR")).join("std"),
            )
            .arg(&src)
            .arg(mode)
            .arg("-o")
            .arg(out)
            .status()
            .expect("run zero");
        assert!(status.success());
    }
    let ll = std::fs::read_to_string(&ll).unwrap();
    assert!(ll.contains("call void @zero_check_step"));
    let rs = std::fs::read_to_string(&rs).unwrap();
    assert!(rs.contains("__zero_check_step"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn check_reports_errors_for_invalid_programs() {
    let dir = temp_dir("invalid");
    let cases = [
        ("empty.zero", ""),
        ("top_and_main.zero", "func main(): 1\nx = 2\n"),
        ("dup.zero", "func f(): 1\nfunc f(): 2\n"),
        ("typed_arg.zero", "func f(x<int>) -> int: x\nf(\"bad\")\n"),
        ("typed_ret.zero", "func f() -> int: \"bad\"\n"),
        ("const.zero", "x = 1<const>\nx = 2\n"),
        ("undef.zero", "print(missing)\n"),
        ("control_missing.zero", "if true:\n    x = 1\n"),
        ("io_missing.zero", "print(\"x\")\n"),
        ("break_outside.zero", "import control\nbreak\n"),
        ("escape.zero", "x = \"\\q\"\n"),
        ("int_overflow.zero", "x = 999999999999999999999999999\n"),
        ("unterminated.zero", "x = \"hello\n"),
    ];
    for (name, src) in cases {
        let path = dir.join(name);
        std::fs::write(&path, src).unwrap();
        let result = catch_unwind(AssertUnwindSafe(|| zeroc_driver::check(&path)));
        assert!(result.is_ok(), "check panicked for {name}");
        assert!(
            !result.unwrap().errors.is_empty(),
            "invalid program {name} produced no error"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn import_depth_cycles_and_limits_are_safe() {
    let dir = temp_dir("imports");
    // Cycle: a.zh <-> b.zh. The loader must terminate.
    std::fs::write(dir.join("a.zh"), "import b\nfunc a(): 1\n").unwrap();
    std::fs::write(dir.join("b.zh"), "import a\nfunc b(): 2\n").unwrap();
    let cycle = dir.join("cycle.zero");
    std::fs::write(&cycle, "import a\nx = a()\n").unwrap();
    let result = catch_unwind(AssertUnwindSafe(|| zeroc_driver::check(&cycle)));
    assert!(result.is_ok(), "cyclic import check panicked");
    assert!(
        result.unwrap().errors.is_empty(),
        "valid cyclic import should load once"
    );

    // Deep chain of local headers.
    let chain = dir.join("chain");
    std::fs::create_dir_all(&chain).unwrap();
    for i in 0..80 {
        let body = if i == 79 {
            format!("func f{i}(): 1\n")
        } else {
            format!("import h{}\nfunc f{i}(): f{}()\n", i + 1, i + 1)
        };
        std::fs::write(chain.join(format!("h{i}.zh")), body).unwrap();
    }
    let deep = chain.join("main.zero");
    std::fs::write(&deep, "import h0\nx = f0()\n").unwrap();
    let res = zeroc_driver::check(&deep);
    assert!(
        res.errors.iter().any(|e| e.message.contains("too deep")),
        "expected import-depth diagnostic, got {:?}",
        res.errors.iter().map(|e| &e.message).collect::<Vec<_>>()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[allow(dead_code)]
fn _keep_path_type(_: &Path) {}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0
    }
    fn pick<'a>(&mut self, items: &'a [&'a str]) -> &'a str {
        items[(self.next() as usize) % items.len()]
    }
    fn range(&mut self, max: usize) -> usize {
        (self.next() as usize) % max
    }
}

fn gen_expr(rng: &mut Rng, depth: usize, has_sys: bool) -> String {
    if depth == 0 || rng.range(3) == 0 {
        return rng
            .pick(&[
                "x",
                "y",
                "a",
                "b",
                "0",
                "1",
                "2",
                "42",
                "-1",
                "3.14",
                "true",
                "false",
                "NULL",
                "\"s\"",
                "\"a\\n\"",
                "type_to<int>(\"42\")",
                "type_to<string>(1)",
                "type_to<bool>(0)",
                "input_s()",
            ])
            .to_string();
    }
    match rng.range(5) {
        0 => {
            let op = rng.pick(&[
                "+", "-", "*", "/", "%", "==", "!=", "<", "<=", ">", ">=", "and", "or",
            ]);
            format!(
                "({} {op} {})",
                gen_expr(rng, depth - 1, has_sys),
                gen_expr(rng, depth - 1, has_sys)
            )
        }
        1 => format!("!({})", gen_expr(rng, depth - 1, has_sys)),
        2 => format!("-({})", gen_expr(rng, depth - 1, has_sys)),
        3 => format!(
            "f0({}, {})",
            gen_expr(rng, depth - 1, has_sys),
            gen_expr(rng, depth - 1, has_sys)
        ),
        _ if has_sys => format!(
            "({} +<path> {})",
            gen_expr(rng, depth - 1, has_sys),
            gen_expr(rng, depth - 1, has_sys)
        ),
        _ => format!("print(\"{{}}\\n\", {})", gen_expr(rng, depth - 1, has_sys)),
    }
}

fn indent_lines(text: &str, spaces: usize) -> String {
    let pad = " ".repeat(spaces);
    text.lines()
        .map(|line| {
            if line.trim().is_empty() {
                String::new()
            } else {
                format!("{pad}{line}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn gen_block_stmt(
    rng: &mut Rng,
    depth: usize,
    has_sys: bool,
    in_loop: bool,
    in_func: bool,
) -> String {
    let base = |rng: &mut Rng| {
        let expr = gen_expr(rng, 1, has_sys);
        match rng.range(8) {
            0 => format!("x = {expr}"),
            1 => format!("x += {expr}"),
            2 => format!("x -= {expr}"),
            3 => "s = \"v\"".to_string(),
            4 => format!("print(\"{{}}\\n\", {expr})"),
            5 if in_loop => "continue".to_string(),
            6 if in_loop => "break".to_string(),
            7 if in_func => format!("return {expr}"),
            _ => format!("y = {expr}"),
        }
    };
    if depth == 0 {
        return base(rng);
    }
    match rng.range(8) {
        0 => {
            let then_s = gen_block_stmt(rng, depth - 1, has_sys, in_loop, in_func);
            let else_s = gen_block_stmt(rng, depth - 1, has_sys, in_loop, in_func);
            format!(
                "if x > 0:\n{}\nelse:\n{}",
                indent_lines(&then_s, 4),
                indent_lines(&else_s, 4)
            )
        }
        1 => {
            let cond = gen_expr(rng, 1, has_sys);
            let body = gen_block_stmt(rng, depth - 1, has_sys, in_loop, in_func);
            format!("while {cond}:\n{}", indent_lines(&body, 4))
        }
        2 => {
            let body = gen_block_stmt(rng, depth - 1, has_sys, true, in_func);
            format!("for i in 0..3:\n{}", indent_lines(&body, 4))
        }
        3 => {
            let body = gen_block_stmt(rng, depth - 1, has_sys, true, in_func);
            format!(
                "for i in from(0).to(3).step(1):\n{}",
                indent_lines(&body, 4)
            )
        }
        4 => {
            let body = gen_block_stmt(rng, depth - 1, has_sys, true, in_func);
            format!("each ch in \"ab\":\n{}", indent_lines(&body, 4))
        }
        5 => {
            let body = gen_block_stmt(rng, depth - 1, has_sys, in_loop, in_func);
            let def = gen_block_stmt(rng, depth - 1, has_sys, in_loop, in_func);
            format!(
                "switch x:\n    case 1:\n{}\n    default:\n{}",
                indent_lines(&body, 8),
                indent_lines(&def, 8)
            )
        }
        6 => {
            let body = gen_block_stmt(rng, depth - 1, has_sys, in_loop, in_func);
            format!("scope highlevel {{\n{}\n}}", indent_lines(&body, 4))
        }
        _ => base(rng),
    }
}

fn gen_program(rng: &mut Rng) -> String {
    let has_sys = rng.range(3) == 0;
    let mut src = String::from("import io\nimport control\n");
    if has_sys {
        src.push_str("import sys\n");
    }
    if rng.range(4) == 0 {
        src.push_str("import strings\n");
    }
    if rng.range(4) == 0 {
        src.push_str("import math\n");
    }
    if rng.range(6) == 0 {
        src.push_str("import sleep\n");
    }
    let typed = rng.range(3) == 0;
    if typed {
        src.push_str("func f0(a<int>, b): {\n    return a\n}\n");
    } else {
        src.push_str("func f0(a, b): {\n    return a\n}\n");
    }
    src.push_str("x = 1\ny = 2\ns = \"init\"\n");
    if rng.range(3) == 0 {
        let body = gen_block_stmt(rng, 2, has_sys, false, true);
        src.push_str(&format!(
            "func helper(x): {{\n{}\n}}\n",
            indent_lines(&body, 4)
        ));
    }
    for _ in 0..(1 + rng.range(8)) {
        src.push_str(&gen_block_stmt(rng, 2, has_sys, false, false));
        src.push('\n');
    }
    src
}

#[test]
fn structured_random_programs_survive_full_pipeline() {
    let dir = temp_dir("structured");
    let path = dir.join("case.zero");
    let mut rng = Rng(0xD1CE_B00C_1234_5678);
    let mut analyzed = 0usize;
    let mut llvm_ok = 0usize;
    for case in 0..3000 {
        let src = gen_program(&mut rng);
        std::fs::write(&path, &src).unwrap();
        let result = catch_unwind(AssertUnwindSafe(|| {
            let _ = zeroc_parser::parse(&src, "<generated>");
            let _ = zeroc_parser::parse_collect(&src, "<generated>");
            let _ = zeroc_fmt::format(&src, "<generated>");
            if let Ok(analysis) = zeroc_driver::analyze(&path) {
                analyzed += 1;
                if zeroc_driver::emit_llvm(&analysis).is_ok() {
                    llvm_ok += 1;
                }
                let _ = zeroc_driver::emit_llvm_for(&analysis, Some("x86_64-unknown-linux-gnu"));
                let _ = zeroc_driver::emit_rust(&analysis);
            }
        }));
        assert!(
            result.is_ok(),
            "pipeline panicked on structured case {case}:\n{src}"
        );
    }
    assert!(
        analyzed >= 100,
        "too few valid generated programs analyzed: {analyzed}"
    );
    assert!(
        llvm_ok >= 50,
        "too few generated programs reached LLVM: {llvm_ok}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn weird_valid_edge_cases_do_not_panic() {
    let dir = temp_dir("edges");
    let mut cases = vec![];
    let params: Vec<String> = (0..64).map(|i| format!("p{i}")).collect();
    let args: Vec<String> = (0..64).map(|i| format!("{i}")).collect();
    cases.push((
        "many_params".to_string(),
        format!(
            "import io\nfunc many({}): {}\nprint(\"{{}}\\n\", many({}))\n",
            params.join(", "),
            params[0],
            args.join(", ")
        ),
    ));
    cases.push((
        "unicode_ident".to_string(),
        "import io\n函数 = 1\nprint(\"{}\\n\", 函数)\n".to_string(),
    ));
    cases.push((
        "empty_body".to_string(),
        "import io\nfunc nothing(): {\n}\nprint(\"{}\\n\", nothing())\n".to_string(),
    ));
    cases.push((
        "many_cases".to_string(),
        format!(
            "import io\nimport control\nx = 0\nswitch x:\n{}    default:\n        x = 1\n",
            (0..200)
                .map(|i| format!("    case {i}:\n        x = {i}\n"))
                .collect::<String>()
        ),
    ));
    cases.push((
        "raw_edge".to_string(),
        "import control\nscope lowlevel {\n    let a = r#\"{\"#;\n    let b = '}';\n    /* } */ // }\n}\nx = 1\n".to_string(),
    ));
    cases.push((
        "win_net_server".to_string(),
        "import io\nimport control\nimport win\nimport network\nimport server\nfunc cb(): 1\nw<win> = {x=1,y=2,size=\"100x100\"}\nw.update()\nw.add.button(x=1,y=1,size=\"10x10\",id=\"b\",onclick=cb)\nx = net.get(\"http://example.com\")\nserver.get(\"/\", cb)\nserver.start(0)\n".to_string(),
    ));
    cases.push((
        "many_statements".to_string(),
        (0..3000).map(|i| format!("x = {i}\n")).collect::<String>(),
    ));
    cases.push((
        "try_catch".to_string(),
        "import io\nimport control\ntry:\n    x = call_sys(\"echo hi\")\ncatch e:\n    print(\"{}\\n\", e)\n".to_string(),
    ));
    for (name, src) in &cases {
        let path = dir.join(format!("{name}.zero"));
        std::fs::write(&path, src).unwrap();
        let result = catch_unwind(AssertUnwindSafe(|| {
            let _ = zeroc_parser::parse(src, name);
            let _ = zeroc_parser::parse_collect(src, name);
            let _ = zeroc_fmt::format(src, name);
            if let Ok(analysis) = zeroc_driver::analyze(&path) {
                let _ = zeroc_driver::emit_llvm(&analysis);
                let _ = zeroc_driver::emit_rust(&analysis);
            }
        }));
        assert!(result.is_ok(), "edge case {name} panicked");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn invalid_utf8_and_directories_return_errors() {
    let dir = temp_dir("ioerrors");
    let bad = dir.join("bad_utf8.zero");
    std::fs::write(&bad, [0xff, 0xfe, 0xfd]).unwrap();
    let result = zeroc_driver::check(&bad);
    assert!(!result.errors.is_empty());
    let dir_input = dir.clone();
    let result = zeroc_driver::check(&dir_input);
    assert!(!result.errors.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}
