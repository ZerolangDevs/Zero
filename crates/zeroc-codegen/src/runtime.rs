//! Runtime sources injected into generated code.

pub(crate) const ZVAL_RUNTIME: &str = r#"// === Zero dynamic value runtime (compiler-injected) ===
use std::any::Any;

#[derive(Clone)]
pub enum ZVal {
    Int(i64),
    Float(f64),
    Str(String),
    Bool(bool),
    Nil,
    List(std::rc::Rc<std::cell::RefCell<Vec<ZVal>>>),
}

impl std::fmt::Debug for ZVal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ZVal::Int(n) => write!(f, "Int({n})"),
            ZVal::Float(v) => write!(f, "Float({v:?})"),
            ZVal::Str(v) => write!(f, "Str({v:?})"),
            ZVal::Bool(v) => write!(f, "Bool({v})"),
            ZVal::Nil => write!(f, "Nil"),
            ZVal::List(v) => write!(f, "List({:p})", std::rc::Rc::as_ptr(v)),
        }
    }
}

fn __zero_escape_repr(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\0' => out.push_str("\\0"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

fn __zero_zval_repr(
    v: &ZVal,
    depth: usize,
    seen: &mut Vec<*const std::cell::RefCell<Vec<ZVal>>>,
) -> String {
    match v {
        ZVal::Int(n) => n.to_string(),
        ZVal::Float(f) => f.to_string(),
        ZVal::Str(s) => {
            if depth > 0 {
                __zero_escape_repr(s)
            } else {
                s.clone()
            }
        }
        ZVal::Bool(b) => b.to_string(),
        ZVal::Nil => "nil".to_string(),
        ZVal::List(inner) => {
            if depth >= 16 {
                return "[...]".to_string();
            }
            let ptr = std::rc::Rc::as_ptr(inner);
            if seen.iter().any(|p| *p == ptr) {
                return "[...]".to_string();
            }
            seen.push(ptr);
            let items = inner.borrow().clone();
            let mut out = String::from("[");
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                out.push_str(&__zero_zval_repr(item, depth + 1, seen));
            }
            out.push(']');
            seen.pop();
            out
        }
    }
}

/// Numeric equality across Int/Float (`1 == 1.0` is true); anything else
/// compares by variant.
impl PartialEq for ZVal {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (ZVal::Int(a), ZVal::Int(b)) => a == b,
            (ZVal::Float(a), ZVal::Float(b)) => a == b,
            (ZVal::Int(a), ZVal::Float(b)) => *a as f64 == *b,
            (ZVal::Float(a), ZVal::Int(b)) => *a == *b as f64,
            (ZVal::Str(a), ZVal::Str(b)) => a == b,
            (ZVal::Bool(a), ZVal::Bool(b)) => a == b,
            (ZVal::Nil, ZVal::Nil) => true,
            (ZVal::List(a), ZVal::List(b)) => std::rc::Rc::ptr_eq(a, b),
            _ => false,
        }
    }
}

impl ZVal {
    #[inline]
    pub fn to_rust_string(&self) -> String {
        let mut seen = Vec::new();
        __zero_zval_repr(self, 0, &mut seen)
    }

    /// Parse one line of input into a value (numbers become Int/Float).
    pub fn from_line(s: &str) -> ZVal {
        let t = s.trim();
        if let Ok(n) = t.parse::<i64>() {
            return ZVal::Int(n);
        }
        if let Ok(f) = t.parse::<f64>() {
            return ZVal::Float(f);
        }
        match t {
            "true" => return ZVal::Bool(true),
            "false" => return ZVal::Bool(false),
            _ => {}
        }
        ZVal::Str(s.to_string())
    }

    /// Truthiness for `&&`, `||`, `!` and conditions.
    #[inline]
    pub fn to_bool(&self) -> bool {
        match self {
            ZVal::Int(n) => *n != 0,
            ZVal::Float(f) => *f != 0.0,
            ZVal::Str(s) => !s.is_empty(),
            ZVal::Bool(b) => *b,
            ZVal::Nil => false,
            ZVal::List(items) => !items.borrow().is_empty(),
        }
    }

    #[inline]
    pub fn as_int(&self) -> Option<i64> {
        match self {
            ZVal::Int(n) => Some(*n),
            _ => None,
        }
    }

    /// Numeric view of a value: `(number, is_float)`. Int is promoted to
    /// f64 so mixed arithmetic works.
    fn as_num(&self) -> Option<(f64, bool)> {
        match self {
            ZVal::Int(n) => Some((*n as f64, false)),
            ZVal::Float(f) => Some((*f, true)),
            _ => None,
        }
    }

    /// `+`: numeric addition (Int stays Int unless a float is involved), or
    /// string concatenation for strings.
    #[inline]
    pub fn add(&self, rhs: &ZVal) -> ZVal {
        match (self, rhs) {
            (ZVal::Int(a), ZVal::Int(b)) => ZVal::Int(a + b),
            (ZVal::Float(a), ZVal::Float(b)) => ZVal::Float(a + b),
            (ZVal::Int(a), ZVal::Float(b)) => ZVal::Float(*a as f64 + b),
            (ZVal::Float(a), ZVal::Int(b)) => ZVal::Float(a + *b as f64),
            (ZVal::Str(a), ZVal::Str(b)) => ZVal::Str(format!("{a}{b}")),
            (ZVal::Str(a), other) => ZVal::Str(format!("{a}{}", other.to_rust_string())),
            (other, ZVal::Str(b)) => ZVal::Str(format!("{}{b}", other.to_rust_string())),
            _ => ZVal::Nil,
        }
    }

    /// `-`: numeric only; non-numeric operands yield Nil.
    #[inline]
    pub fn sub(&self, rhs: &ZVal) -> ZVal {
        match (self, rhs) {
            (ZVal::Int(a), ZVal::Int(b)) => ZVal::Int(a - b),
            (ZVal::Float(a), ZVal::Float(b)) => ZVal::Float(a - b),
            (ZVal::Int(a), ZVal::Float(b)) => ZVal::Float(*a as f64 - b),
            (ZVal::Float(a), ZVal::Int(b)) => ZVal::Float(a - *b as f64),
            _ => ZVal::Nil,
        }
    }

    /// `*`: numeric only; non-numeric operands yield Nil.
    #[inline]
    pub fn mul(&self, rhs: &ZVal) -> ZVal {
        match (self, rhs) {
            (ZVal::Int(a), ZVal::Int(b)) => ZVal::Int(a * b),
            (ZVal::Float(a), ZVal::Float(b)) => ZVal::Float(a * b),
            (ZVal::Int(a), ZVal::Float(b)) => ZVal::Float(*a as f64 * b),
            (ZVal::Float(a), ZVal::Int(b)) => ZVal::Float(a * *b as f64),
            _ => ZVal::Nil,
        }
    }

    /// `/`: integer division for two Ints, float division otherwise.
    /// Division by zero yields Nil.
    #[inline]
    pub fn div(&self, rhs: &ZVal) -> ZVal {
        match (self, rhs) {
            (_, ZVal::Int(0)) | (_, ZVal::Float(0.0)) => ZVal::Nil,
            (ZVal::Int(a), ZVal::Int(b)) => ZVal::Int(a / b),
            (ZVal::Float(a), ZVal::Float(b)) => ZVal::Float(a / b),
            (ZVal::Int(a), ZVal::Float(b)) => ZVal::Float(*a as f64 / b),
            (ZVal::Float(a), ZVal::Int(b)) => ZVal::Float(a / *b as f64),
            _ => ZVal::Nil,
        }
    }

    /// `%`: remainder; integer for two Ints, float otherwise. Zero divisor
    /// yields Nil.
    #[inline]
    pub fn rem(&self, rhs: &ZVal) -> ZVal {
        match (self, rhs) {
            (_, ZVal::Int(0)) | (_, ZVal::Float(0.0)) => ZVal::Nil,
            (ZVal::Int(a), ZVal::Int(b)) => ZVal::Int(a % b),
            (ZVal::Float(a), ZVal::Float(b)) => ZVal::Float(a % b),
            (ZVal::Int(a), ZVal::Float(b)) => ZVal::Float(*a as f64 % b),
            (ZVal::Float(a), ZVal::Int(b)) => ZVal::Float(a % *b as f64),
            _ => ZVal::Nil,
        }
    }

    /// Unary `-`.
    #[inline]
    pub fn neg(&self) -> ZVal {
        match self {
            ZVal::Int(n) => ZVal::Int(-n),
            ZVal::Float(f) => ZVal::Float(-f),
            _ => ZVal::Nil,
        }
    }

    fn cmp_val(&self, rhs: &ZVal) -> Option<std::cmp::Ordering> {
        match (self, rhs) {
            (ZVal::Int(a), ZVal::Int(b)) => Some(a.cmp(b)),
            (ZVal::Float(a), ZVal::Float(b)) => a.partial_cmp(b),
            (ZVal::Int(a), ZVal::Float(b)) => (*a as f64).partial_cmp(b),
            (ZVal::Float(a), ZVal::Int(b)) => a.partial_cmp(&(*b as f64)),
            (ZVal::Str(a), ZVal::Str(b)) => Some(a.cmp(b)),
            _ => None,
        }
    }

    /// Ordered comparisons return `ZVal::Bool(false)` for mixed/invalid types.
    #[inline]
    pub fn lt(&self, rhs: &ZVal) -> ZVal {
        ZVal::Bool(self.cmp_val(rhs) == Some(std::cmp::Ordering::Less))
    }

    #[inline]
    pub fn le(&self, rhs: &ZVal) -> ZVal {
        ZVal::Bool(self.cmp_val(rhs).map_or(false, |o| o != std::cmp::Ordering::Greater))
    }

    #[inline]
    pub fn gt(&self, rhs: &ZVal) -> ZVal {
        ZVal::Bool(self.cmp_val(rhs) == Some(std::cmp::Ordering::Greater))
    }

    #[inline]
    pub fn ge(&self, rhs: &ZVal) -> ZVal {
        ZVal::Bool(self.cmp_val(rhs).map_or(false, |o| o != std::cmp::Ordering::Less))
    }
}

// === First-class lists + stable Timsort (compiler-injected) ===

const __ZERO_LIST_MAX: usize = 1_048_576;

fn __zero_list_pos(index: &ZVal) -> Option<usize> {
    let n = index.as_int()?;
    if n < 0 {
        return None;
    }
    let pos = n as usize;
    if pos >= __ZERO_LIST_MAX {
        None
    } else {
        Some(pos)
    }
}

fn __zero_cmp_f64(x: f64, y: f64) -> std::cmp::Ordering {
    match x.partial_cmp(&y) {
        Some(order) => order,
        None => {
            let nx = x.is_nan();
            let ny = y.is_nan();
            if nx && ny {
                std::cmp::Ordering::Equal
            } else if nx {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Less
            }
        }
    }
}

fn __zero_sort_cmp(a: &ZVal, b: &ZVal) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let an = matches!(a, ZVal::Int(_) | ZVal::Float(_));
    let bn = matches!(b, ZVal::Int(_) | ZVal::Float(_));
    if an && bn {
        return match (a, b) {
            (ZVal::Int(x), ZVal::Int(y)) => x.cmp(y),
            (ZVal::Float(x), ZVal::Float(y)) => __zero_cmp_f64(*x, *y),
            (ZVal::Int(x), ZVal::Float(y)) => __zero_cmp_f64(*x as f64, *y),
            (ZVal::Float(x), ZVal::Int(y)) => __zero_cmp_f64(*x, *y as f64),
            _ => Ordering::Equal,
        };
    }
    let rank = |v: &ZVal| match v {
        ZVal::Nil => 0u8,
        ZVal::Bool(_) => 1,
        ZVal::Int(_) | ZVal::Float(_) => 2,
        ZVal::Str(_) => 3,
        ZVal::List(_) => 4,
    };
    let ar = rank(a);
    let br = rank(b);
    if ar != br {
        return ar.cmp(&br);
    }
    match (a, b) {
        (ZVal::Nil, ZVal::Nil) => Ordering::Equal,
        (ZVal::Bool(x), ZVal::Bool(y)) => x.cmp(y),
        (ZVal::Str(x), ZVal::Str(y)) => x.cmp(y),
        (ZVal::List(_), ZVal::List(_)) => Ordering::Equal,
        _ => Ordering::Equal,
    }
}

fn __zero_min_run(mut n: usize) -> usize {
    let mut r = 0usize;
    while n >= 64 {
        r |= n & 1;
        n >>= 1;
    }
    n + r
}

fn __zero_binary_insertion(items: &mut Vec<ZVal>, lo: usize, start: usize, hi: usize) {
    use std::cmp::Ordering;
    for i in start..hi {
        if __zero_sort_cmp(&items[i - 1], &items[i]) != Ordering::Greater {
            continue;
        }
        let pivot = items.remove(i);
        let mut left = lo;
        let mut right = i;
        while left < right {
            let mid = left + (right - left) / 2;
            if __zero_sort_cmp(&items[mid], &pivot) != Ordering::Greater {
                left = mid + 1;
            } else {
                right = mid;
            }
        }
        items.insert(left, pivot);
    }
}

fn __zero_merge_runs(items: &mut Vec<ZVal>, base: usize, left: usize, right: usize) {
    use std::cmp::Ordering;
    if left == 0 || right == 0 {
        return;
    }
    let mid = base + left;
    let end = mid + right;
    if __zero_sort_cmp(&items[mid - 1], &items[mid]) != Ordering::Greater {
        return;
    }
    let left_copy = items[base..mid].to_vec();
    let mut i = 0usize;
    let mut j = mid;
    let mut k = base;
    while i < left && j < end {
        if __zero_sort_cmp(&left_copy[i], &items[j]) != Ordering::Greater {
            items[k] = left_copy[i].clone();
            i += 1;
        } else {
            let moved = items[j].clone();
            items[k] = moved;
            j += 1;
        }
        k += 1;
    }
    while i < left {
        items[k] = left_copy[i].clone();
        i += 1;
        k += 1;
    }
}

fn __zero_merge_at(items: &mut Vec<ZVal>, stack: &mut Vec<(usize, usize)>, k: usize) {
    let base = stack[k].0;
    let left = stack[k].1;
    let right = stack[k + 1].1;
    __zero_merge_runs(items, base, left, right);
    stack[k].1 = left + right;
    stack.remove(k + 1);
}

fn __zero_timsort(items: &mut Vec<ZVal>) {
    use std::cmp::Ordering;
    let n = items.len();
    if n < 2 {
        return;
    }
    let minrun = __zero_min_run(n);
    let mut stack: Vec<(usize, usize)> = Vec::new();
    let mut lo = 0usize;
    while lo < n {
        let mut run_hi = lo + 1;
        if run_hi < n {
            if __zero_sort_cmp(&items[lo], &items[lo + 1]) == Ordering::Less {
                while run_hi < n
                    && __zero_sort_cmp(&items[run_hi - 1], &items[run_hi]) != Ordering::Greater
                {
                    run_hi += 1;
                }
            } else {
                while run_hi < n
                    && __zero_sort_cmp(&items[run_hi - 1], &items[run_hi]) == Ordering::Greater
                {
                    run_hi += 1;
                }
                items[lo..run_hi].reverse();
            }
        }
        let mut end = run_hi;
        if end - lo < minrun {
            let force = (lo + minrun).min(n);
            __zero_binary_insertion(items, lo, run_hi, force);
            end = force;
        }
        stack.push((lo, end - lo));
        loop {
            let sp = stack.len();
            if sp >= 3 && stack[sp - 3].1 <= stack[sp - 2].1 + stack[sp - 1].1 {
                let k = if stack[sp - 3].1 < stack[sp - 1].1 {
                    sp - 3
                } else {
                    sp - 2
                };
                __zero_merge_at(items, &mut stack, k);
            } else if sp >= 2 && stack[sp - 2].1 <= stack[sp - 1].1 {
                __zero_merge_at(items, &mut stack, sp - 2);
            } else {
                break;
            }
        }
        lo = end;
    }
    while stack.len() > 1 {
        let sp = stack.len();
        let k = if sp >= 3 && stack[sp - 3].1 < stack[sp - 1].1 {
            sp - 3
        } else {
            sp - 2
        };
        __zero_merge_at(items, &mut stack, k);
    }
}

pub fn __zero_list_new() -> ZVal {
    ZVal::List(std::rc::Rc::new(std::cell::RefCell::new(Vec::new())))
}

pub fn __zero_list_get(list: &ZVal, index: &ZVal) -> ZVal {
    let ZVal::List(inner) = list else {
        return ZVal::Nil;
    };
    let Some(i) = __zero_list_pos(index) else {
        return ZVal::Nil;
    };
    inner.borrow().get(i).cloned().unwrap_or(ZVal::Nil)
}

pub fn __zero_list_set(list: &ZVal, index: &ZVal, value: &ZVal) -> ZVal {
    let ZVal::List(inner) = list else {
        return ZVal::Nil;
    };
    let Some(i) = __zero_list_pos(index) else {
        return ZVal::Nil;
    };
    let mut items = inner.borrow_mut();
    if items.len() <= i {
        items.resize(i + 1, ZVal::Nil);
    }
    let stored = value.clone();
    items[i] = stored.clone();
    stored
}

pub fn __zero_list_child(list: &ZVal, index: &ZVal) -> ZVal {
    let ZVal::List(inner) = list else {
        return ZVal::Nil;
    };
    let Some(i) = __zero_list_pos(index) else {
        return ZVal::Nil;
    };
    let mut items = inner.borrow_mut();
    if items.len() <= i {
        items.resize(i + 1, ZVal::Nil);
    }
    let current = items[i].clone();
    match current {
        ZVal::List(child) => ZVal::List(child),
        ZVal::Nil => {
            let child = __zero_list_new();
            items[i] = child.clone();
            child
        }
        _ => ZVal::Nil,
    }
}

pub fn __zero_list_len(list: &ZVal) -> ZVal {
    match list {
        ZVal::List(inner) => ZVal::Int(inner.borrow().len() as i64),
        _ => ZVal::Int(0),
    }
}

pub fn __zero_list_pop(list: &ZVal) -> ZVal {
    match list {
        ZVal::List(inner) => inner.borrow_mut().pop().unwrap_or(ZVal::Nil),
        _ => ZVal::Nil,
    }
}

pub fn __zero_list_sort(list: &ZVal) -> ZVal {
    let ZVal::List(inner) = list else {
        return ZVal::Nil;
    };
    {
        let mut items = inner.borrow_mut();
        __zero_timsort(&mut items);
    }
    list.clone()
}

impl std::fmt::Display for ZVal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.to_rust_string())
    }
}

impl std::process::Termination for ZVal {
    fn report(self) -> std::process::ExitCode {
        std::process::ExitCode::SUCCESS
    }
}

/// Replace `{}` placeholders with the string form of each argument.
pub fn __zero_format(fmt: &str, args: &[ZVal]) -> String {
    let mut out = String::new();
    let mut rest = fmt;
    let mut iter = args.iter();
    while let Some(pos) = rest.find("{}") {
        out.push_str(&rest[..pos]);
        match iter.next() {
            Some(v) => out.push_str(&v.to_rust_string()),
            None => out.push_str("{}"),
        }
        rest = &rest[pos + 2..];
    }
    out.push_str(rest);
    out
}

/// Declared Zero types, used by runtime type checks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ZValType {
    Int,
    Float,
    Str,
    Bool,
}

/// Verify a loop step at runtime; step zero is rejected before looping.
pub fn __zero_check_step(step: i64) -> i64 {
    if step == 0 {
        eprintln!("__ZERO_STEP_ERROR_TEMPLATE__");
        std::process::exit(1);
    }
    step
}

/// Verify a value against a declared type; on mismatch print an error and
/// exit. Returns the value unchanged when it matches.
pub fn __zero_check_type(v: &ZVal, ty: ZValType) -> ZVal {
    let ok = match ty {
        ZValType::Int => matches!(v, ZVal::Int(_)),
        ZValType::Float => matches!(v, ZVal::Float(_)),
        ZValType::Str => matches!(v, ZVal::Str(_)),
        ZValType::Bool => matches!(v, ZVal::Bool(_)),
    };
    if ok {
        v.clone()
    } else {
        let __zero_msg = "__ZERO_TYPE_ERROR_TEMPLATE__"
            .replace("{ty}", &format!("{:?}", ty))
            .replace("{v}", &format!("{:?}", v));
        eprintln!("{}", __zero_msg);
        std::process::exit(1);
    }
}

// --- type_to<T> conversions ---

/// Convert any value to an integer (`type_to<int>(x)`).
pub fn __zero_to_int(v: &ZVal) -> ZVal {
    match v {
        ZVal::Int(n) => ZVal::Int(*n),
        ZVal::Float(f) => ZVal::Int(*f as i64),
        ZVal::Str(s) => match s.trim().parse::<i64>() {
            Ok(n) => ZVal::Int(n),
            Err(_) => ZVal::Nil,
        },
        ZVal::Bool(b) => ZVal::Int(if *b { 1 } else { 0 }),
        ZVal::Nil | ZVal::List(_) => ZVal::Nil,
    }
}

/// Convert any value to a float (`type_to<float>(x)`).
pub fn __zero_to_float(v: &ZVal) -> ZVal {
    match v {
        ZVal::Int(n) => ZVal::Float(*n as f64),
        ZVal::Float(f) => ZVal::Float(*f),
        ZVal::Str(s) => match s.trim().parse::<f64>() {
            Ok(f) => ZVal::Float(f),
            Err(_) => ZVal::Nil,
        },
        ZVal::Bool(b) => ZVal::Float(if *b { 1.0 } else { 0.0 }),
        ZVal::Nil | ZVal::List(_) => ZVal::Nil,
    }
}

/// Convert any value to its string form (`type_to<string>(x)`).
pub fn __zero_to_str(v: &ZVal) -> ZVal {
    ZVal::Str(v.to_rust_string())
}

/// Convert any value to a boolean (`type_to<bool>(x)`).
pub fn __zero_to_bool(v: &ZVal) -> ZVal {
    ZVal::Bool(v.to_bool())
}
"#;

/// Runtime support: `call_sys` bridges to the platform shell.
pub(crate) fn preamble() -> String {
    "// === Zero runtime helpers ===\n\
     #[cfg(windows)]\n\
     fn __zero_sys(command: &str) -> i32 {\n\
     \x20   let status = std::process::Command::new(\"cmd\")\n\
     \x20       .args([\"/C\", command])\n\
     \x20       .status()\n\
     \x20       .expect(\"__zero_sys: failed to run system command\");\n\
     \x20   status.code().unwrap_or(-1)\n\
     }\n\
     \n\
     #[cfg(not(windows))]\n\
     fn __zero_sys(command: &str) -> i32 {\n\
     \x20   let status = std::process::Command::new(\"sh\")\n\
     \x20       .args([\"-c\", command])\n\
     \x20       .status()\n\
     \x20       .expect(\"__zero_sys: failed to run system command\");\n\
     \x20   status.code().unwrap_or(-1)\n\
     }"
    .to_string()
}
