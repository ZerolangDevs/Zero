//! Statements in the Zero language.

use crate::diag::Span;
use crate::{Block, Expr, ScopeKind};

#[derive(Debug, Clone)]
pub enum Stmt {
    /// Dynamic variable: `name = expr` creates or overwrites a variable of
    /// any type. No type annotations. `name = expr<const>` is immutable.
    /// Compound forms (`+=`, `-=`, `*=`) are desugared by the parser into
    /// `name = name op expr`.
    Assign {
        name: String,
        value: Expr,
        is_const: bool,
        span: Span,
    },
    /// `list x` — create/set a variable to a new empty list.
    ListDecl {
        name: String,
        span: Span,
    },
    /// `target[index...] = value` or compound `+=`, `-=`, `*=` on a list
    /// element. `target` is an `Expr::Index` chain rooted at a variable.
    IndexAssign {
        target: Expr,
        op: Option<crate::BinOp>,
        value: Expr,
        span: Span,
    },
    Expr(Expr),
    Return {
        value: Option<Expr>,
    },
    /// Create a window: `name<win> = { x=..., y=..., size=... }`.
    /// Requires `import win`.
    WinCreate {
        name: String,
        args: Vec<(String, Expr)>,
        span: Span,
    },
    /// `break` — exit the innermost loop (requires `import control`).
    Break {
        span: Span,
    },
    /// `continue` — skip to the next iteration (requires `import control`).
    Continue {
        span: Span,
    },
    Scope {
        kind: ScopeKind,
        block: Block,
        span: Span,
    },
    /// `if cond: body else_if cond: body else: body`
    If {
        cond: Expr,
        then: Block,
        else_ifs: Vec<(Expr, Block)>,
        else_branch: Option<Block>,
    },
    /// `while cond: body`
    While {
        cond: Expr,
        body: Block,
    },
    /// `for var in start..end: body` (or `..=`, or the fluent range
    /// `from(x).to(y).step(z)`).
    For {
        var: String,
        start: Expr,
        end: Expr,
        inclusive: bool,
        /// Iteration step (defaults to 1).
        step: Expr,
        body: Block,
    },
    /// `each var in iter: body` - iterates over a range (Int) or chars (Str)
    Each {
        var: String,
        iter: Expr,
        body: Block,
    },
    /// `switch value: { case v: body ... default: body }`
    Switch {
        value: Expr,
        arms: Vec<(Expr, Block)>,
        default: Option<Block>,
    },
    /// `try: body catch var: body`
    Try {
        body: Block,
        catch_var: Option<String>,
        catch_body: Option<Block>,
    },
}
