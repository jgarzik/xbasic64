//! Semantic analysis.
//!
//! Runs between the parser and the code generator. Its job is to answer the
//! questions codegen would otherwise have to guess at, and to reject bad
//! programs with a diagnostic instead of a panic or a linker error.
//!
//! Before this pass existed, an unknown name was emitted as a call to
//! `_proc_<NAME>` and surfaced as `ld: undefined reference to _proc_PRIN`, and
//! an undeclared array aborted the compiler with a Rust panic. Both are now
//! errors that name the offending identifier and the line it is on.
//!
//! # What it collects
//!
//! [`Symbols`] records every procedure (with its parameter list), every array
//! declaration and its rank, and every branch target -- both numeric line
//! numbers and named labels.
//!
//! # Scoping
//!
//! Arrays are tracked per scope, since a `DIM` inside a procedure is local to
//! it and shadows a module-level array of the same name. Scalars need no such
//! table: their type comes from the name's suffix.

// Copyright (c) 2025-2026 Jeff Garzik
// SPDX-License-Identifier: MIT

use crate::lexer::normalized;
use crate::parser::*;
use std::collections::{HashMap, HashSet};

mod check;
mod collect;
mod def_type;
mod expr;

use def_type::apply_default_types;

/// Highest BASIC file number the runtime's handle table has a slot for.
///
/// The table is 16 pointers wide and slot 0 is the console, so a program may
/// use 1 through 15.
/// The most variables one INPUT statement may read; the runtime's field table
/// (`MAX_INPUT_FIELDS` in input.s) holds this many.
pub const MAX_INPUT_VARS: usize = 64;

pub const MAX_FILE_NUM: i64 = 15;

/// Builtin functions, with the argument counts they accept.
///
/// Kept here rather than in codegen so that "is this name known?" has a single
/// answer. Codegen still owns *how* each one is emitted.
const BUILTINS: &[(&str, usize, usize)] = &[
    // name, min args, max args
    ("ABS", 1, 1),
    ("ASC", 1, 1),
    ("ATN", 1, 1),
    ("CDBL", 1, 1),
    ("CHR$", 1, 1),
    ("CINT", 1, 1),
    ("CLNG", 1, 1),
    ("COMMAND$", 0, 0),
    ("COS", 1, 1),
    ("CSNG", 1, 1),
    ("CVD", 1, 1),
    ("CVI", 1, 1),
    ("CVL", 1, 1),
    ("CVS", 1, 1),
    ("ENVIRON$", 1, 1),
    ("EOF", 1, 1),
    ("EXP", 1, 1),
    ("FIX", 1, 1),
    ("FREEFILE", 0, 0),
    ("HEX$", 1, 1),
    ("INSTR", 2, 3),
    ("INT", 1, 1),
    ("LBOUND", 1, 2),
    ("LCASE$", 1, 1),
    ("LEFT$", 2, 2),
    ("LEN", 1, 1),
    ("LOC", 1, 1),
    ("LOF", 1, 1),
    ("LTRIM$", 1, 1),
    ("LOG", 1, 1),
    ("MID$", 2, 3),
    ("MKD$", 1, 1),
    ("MKI$", 1, 1),
    ("MKL$", 1, 1),
    ("MKS$", 1, 1),
    ("OCT$", 1, 1),
    ("POS", 1, 1),
    ("DATE$", 0, 0),
    ("TIME$", 0, 0),
    ("FRE", 1, 1),
    ("RIGHT$", 2, 2),
    ("RTRIM$", 1, 1),
    ("RND", 0, 1),
    ("SEEK", 1, 1),
    ("SGN", 1, 1),
    ("SPC", 1, 1),
    ("SIN", 1, 1),
    ("SPACE$", 1, 1),
    ("SQR", 1, 1),
    ("STR$", 1, 1),
    ("STRING$", 2, 2),
    ("TAB", 1, 1),
    ("UBOUND", 1, 2),
    ("UCASE$", 1, 1),
    ("TAN", 1, 1),
    ("TIMER", 0, 1),
    // Both take no argument at all, so a bare mention of either is a call --
    // see `is_zero_arg_builtin`, without which they would read as variables
    // nobody ever wrote.
    ("ERR", 0, 0),
    ("ERL", 0, 0),
    ("VAL", 1, 1),
];

/// GW-BASIC names xbasic64 does not implement, and what to say about each.
///
/// Without this table these names are not errors at all: an unrecognised name
/// is simply a new variable, so `PRINT DATE$` printed an empty string and
/// `ON ERROR GOTO 100` compiled into a computed GOTO on a variable that is
/// always zero -- falling through, silently, exactly where a program expected
/// its error handler to take over. A GW-BASIC program would compile clean and
/// then misbehave at run time, which is the worst outcome available.
///
/// The second field is the reason, phrased to say whether waiting will help.
/// LANGREF's "Not supported" section is the prose version of this table; the
/// two are meant to be read together.
const UNSUPPORTED: &[(&str, &str)] = &[
    // Planned: implementable on both platforms, not written yet.
    // Not "unimplemented": ERROR n works. It stays here so that every *other*
    // mention -- `PRINT ERROR`, `X = ERROR + 1` -- says why rather than
    // becoming a variable that reads as zero.
    (
        "ERROR",
        "ERROR is a statement, not a value; write ERROR n to raise error n",
    ),
    (
        "INKEY$",
        "INKEY$ needs raw console input, which is not implemented yet",
    ),
    ("INPUT$", "INPUT$ is not implemented yet"),
    ("CSRLIN", "console cursor position is not implemented yet"),
    ("VIEW", "console windowing is not implemented yet"),
    ("FILES", "FILES is not implemented yet"),
    (
        "MKSMBF$",
        "Microsoft Binary Format conversion is not supported",
    ),
    (
        "MKDMBF$",
        "Microsoft Binary Format conversion is not supported",
    ),
    (
        "CVSMBF",
        "Microsoft Binary Format conversion is not supported",
    ),
    (
        "CVDMBF",
        "Microsoft Binary Format conversion is not supported",
    ),
    ("FILEATTR", "FILEATTR is not implemented yet"),
    (
        "SADD",
        "direct string addresses have no meaning in a 64-bit hosted program",
    ),
    ("SETMEM", "SETMEM sets interpreter memory limits"),
    // Refused for now with a reason, rather than a promise about the future.
    // Some of these describe a machine xbasic64 does not target -- the 8086's
    // memory map, its I/O ports, its display adapters -- and some are simply
    // not written yet.
    (
        "PEEK",
        "direct memory access has no meaning in a 64-bit hosted program",
    ),
    (
        "POKE",
        "direct memory access has no meaning in a 64-bit hosted program",
    ),
    (
        "VARPTR",
        "direct memory access has no meaning in a 64-bit hosted program",
    ),
    (
        "VARPTR$",
        "direct memory access has no meaning in a 64-bit hosted program",
    ),
    ("VARSEG", "a flat 64-bit address space has no segments"),
    ("USR", "USR calls 8086 machine code; use a SUB instead"),
    ("INP", "port I/O is not available to a user-mode program"),
    ("OUT", "port I/O is not available to a user-mode program"),
    ("WAIT", "port I/O is not available to a user-mode program"),
    ("BLOAD", "memory images are tied to the 8086 memory map"),
    ("BSAVE", "memory images are tied to the 8086 memory map"),
    ("SCREEN", "graphics modes are not supported"),
    ("PSET", "graphics is not supported by this compiler"),
    ("PRESET", "graphics is not supported by this compiler"),
    ("CIRCLE", "graphics is not supported by this compiler"),
    ("PAINT", "graphics is not supported by this compiler"),
    ("DRAW", "graphics is not supported by this compiler"),
    ("PALETTE", "graphics is not supported by this compiler"),
    ("WINDOW", "graphics is not supported by this compiler"),
    ("PMAP", "graphics is not supported by this compiler"),
    ("POINT", "graphics is not supported by this compiler"),
    ("SOUND", "SOUND is not implemented yet"),
    ("PLAY", "PLAY is not implemented yet"),
    ("PEN", "light-pen input is not supported"),
    ("STICK", "joystick input is not supported"),
    ("STRIG", "joystick input is not supported"),
    ("KEY", "KEY is not implemented yet"),
    ("ERDEV", "device error codes are specific to MS-DOS drivers"),
    (
        "EXTERR",
        "extended error codes are specific to MS-DOS; use ERR and ERL",
    ),
    (
        "ERDEV$",
        "device error codes are specific to MS-DOS drivers",
    ),
    (
        "IOCTL",
        "device control strings are specific to MS-DOS drivers",
    ),
    (
        "IOCTL$",
        "device control strings are specific to MS-DOS drivers",
    ),
    ("MOTOR", "there is no cassette motor to control"),
    ("COM", "serial-port event trapping is not supported"),
    ("PCOPY", "video pages are not supported"),
    ("LPRINT", "LPRINT is not implemented yet"),
    ("LPOS", "LPOS is not implemented yet"),
    (
        "LCOPY",
        "LCOPY copies the screen to a printer, which is not supported",
    ),
    (
        "CHAIN",
        "a compiled program cannot load another program's code",
    ),
    ("COMMON", "COMMON passes variables to a CHAINed program"),
    ("RUN", "RUN is an interpreter command"),
    ("LOAD", "LOAD is an interpreter command"),
    ("SAVE", "SAVE is an interpreter command"),
    ("MERGE", "MERGE is an interpreter command"),
    ("LIST", "LIST is an interpreter command"),
    ("LLIST", "LLIST is an interpreter command"),
    ("DELETE", "DELETE is an interpreter command"),
    ("NEW", "NEW is an interpreter command"),
    ("EDIT", "EDIT is an interpreter command"),
    ("RENUM", "RENUM is an interpreter command"),
    ("AUTO", "AUTO is an interpreter command"),
    ("CONT", "CONT is an interpreter command"),
    ("TRON", "TRON is an interpreter command"),
    ("TROFF", "TROFF is an interpreter command"),
];

/// The reason a GW-BASIC name is unavailable, when it is one this compiler
/// knows about but does not implement.
pub fn unsupported_reason(name: &str) -> Option<&'static str> {
    let upper = name.to_uppercase();
    UNSUPPORTED
        .iter()
        .find(|(n, _)| *n == upper)
        .map(|(_, why)| *why)
}

/// Whether a bare identifier of this name is a call rather than a variable.
///
/// `TIMER` and `RND` are the only builtins that take no argument, so a bare
/// mention of either is a call. Without this they parsed as ordinary variable
/// reads and quietly returned the zero of a slot nobody ever wrote.
pub fn is_zero_arg_builtin(name: &str) -> bool {
    builtin(normalized(name)).is_some_and(|(_, min, _)| *min == 0)
}

fn builtin(name: &str) -> Option<&'static (&'static str, usize, usize)> {
    BUILTINS.iter().find(|(n, _, _)| *n == name)
}

/// A procedure declaration.
#[derive(Debug, Clone)]
pub struct ProcInfo {
    pub is_function: bool,
    pub params: Vec<Param>,
    /// Result type from `FUNCTION f AS T`; None means the name's suffix
    /// decides, which is also the only option for a SUB.
    pub ret_ty: Option<TypeRef>,
    pub line: u32,
}

/// Layout of one field within a record.
#[derive(Debug, Clone)]
pub struct FieldInfo {
    /// Offset from the start of the record, in 8-byte words.
    pub word: i32,
    pub ty: TypeRef,
}

/// A user-defined TYPE, laid out.
///
/// Every field occupies a whole number of 8-byte words, matching how scalars
/// are stored everywhere else, so a field is addressed the same way a variable
/// is: a base location plus a word offset.
#[derive(Debug, Clone, Default)]
pub struct RecordInfo {
    /// Fields in declaration order, by upper-case name.
    pub fields: Vec<(String, FieldInfo)>,
    /// Total size in 8-byte words.
    pub words: i32,
    pub line: u32,
}

impl RecordInfo {
    pub fn field(&self, name: &str) -> Option<&FieldInfo> {
        let upper = name.to_uppercase();
        self.fields
            .iter()
            .find(|(n, _)| *n == upper)
            .map(|(_, f)| f)
    }
}

/// An array declaration.
#[derive(Debug, Clone)]
pub struct ArrayInfo {
    pub rank: usize,
    pub line: u32,
    /// Some DIM or REDIM of it gives a lower bound (`1 TO 10`), so a
    /// subscript has to have the lower bound taken off. Under OPTION BASE 1
    /// every array has one too; codegen checks that itself.
    pub has_lower: bool,
    /// No DIM declares it: it was created by being used, as GW-BASIC does.
    pub implicit: bool,
}

/// Which scope a name was declared in.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Scope {
    Module,
    Proc(String),
}

/// Everything the analysis learned about a program.
#[derive(Clone, Debug, Default)]
pub struct Symbols {
    pub procs: HashMap<String, ProcInfo>,
    pub arrays: HashMap<(Scope, String), ArrayInfo>,
    /// Named labels (`Retry:`) available as branch targets, and the scope
    /// each one is in.
    ///
    /// A branch may not leave its scope: module code and each procedure have
    /// their own frame, so code reached across the boundary would run with the
    /// wrong one. An `ON ERROR` handler and a `RESUME` target must be at
    /// module level.
    pub labels: HashMap<String, Scope>,
    /// Numeric line-number labels available as branch targets, likewise.
    pub lines: HashMap<u32, Scope>,
    /// CONST names and their folded values.
    pub consts: HashMap<String, Literal>,
    /// Lowest legal subscript, set by OPTION BASE. Defaults to 0.
    pub option_base: i64,
    /// User-defined TYPEs, by upper-case name.
    pub records: HashMap<String, RecordInfo>,
    /// Variables declared with `DIM ... AS` (scalars), by (scope, upper-case name).
    pub typed_vars: HashMap<(Scope, String), TypeRef>,
    /// Arrays declared with `DIM a(n) AS` or `SUB f(a() AS T)`, by (scope, upper-case name).
    pub typed_arrays: HashMap<(Scope, String), TypeRef>,
    /// Module-level scalars and arrays `DIM SHARED` makes visible inside every
    /// procedure.
    pub shared_all: NameSets,
    /// Per procedure, the module-level names its SHARED statements use.
    pub proc_shared: HashMap<String, NameSets>,
    /// Per procedure, the locals its STATIC statements keep between calls.
    pub proc_static: HashMap<String, NameSets>,
    /// Procedures declared `SUB name STATIC`, whose every local is static.
    pub static_procs: HashSet<String>,
    /// FUNCTIONs written as `DEF FN`, which see every module-level name.
    pub def_fns: HashSet<String>,
}

/// Upper-case names of scalars and of arrays, which BASIC keeps apart: `A`
/// and `A()` are different things.
#[derive(Debug, Default, Clone)]
pub struct NameSets {
    pub vars: HashSet<String>,
    pub arrays: HashSet<String>,
}

impl NameSets {
    pub(super) fn insert(&mut self, name: &str, array: bool) {
        let upper = name.to_uppercase();
        if array {
            self.arrays.insert(upper);
        } else {
            self.vars.insert(upper);
        }
    }

    pub(super) fn contains(&self, name: &str, array: bool) -> bool {
        let upper = name.to_uppercase();
        if array {
            self.arrays.contains(&upper)
        } else {
            self.vars.contains(&upper)
        }
    }
}

impl Symbols {
    /// Whether procedure `proc` uses the module-level `name` (an array when
    /// `array`) rather than a local of its own, as QuickBASIC decides it: the
    /// module DIMs it SHARED, or the procedure says SHARED. A DEF FN is part
    /// of the module and sees everything. A procedure used to see every name
    /// the module used.
    pub fn shares(&self, proc: &str, name: &str, array: bool) -> bool {
        self.def_fns.contains(&proc.to_uppercase())
            || self.shared_all.contains(name, array)
            || self
                .proc_shared
                .get(&proc.to_uppercase())
                .is_some_and(|s| s.contains(name, array))
    }

    /// Whether procedure `proc`'s own `name` keeps its value between calls.
    pub fn is_static(&self, proc: &str, name: &str, array: bool) -> bool {
        self.static_procs.contains(&proc.to_uppercase())
            || self
                .proc_static
                .get(&proc.to_uppercase())
                .is_some_and(|s| s.contains(name, array))
    }

    /// Size of a declared type, in 8-byte words.
    ///
    /// A string field is a (pointer, length) pair, so two words; a fixed-length
    /// string is stored the same way, with its declared length used only to
    /// pad or truncate on assignment.
    pub fn type_words(&self, ty: &TypeRef) -> i32 {
        match ty {
            TypeRef::Integer | TypeRef::Long | TypeRef::Single | TypeRef::Double => 1,
            TypeRef::FixedString(_) => 2,
            TypeRef::Record(name) => self
                .records
                .get(normalized(name))
                .map(|r| r.words)
                .unwrap_or(1),
        }
    }

    /// Packed QuickBASIC on-disk byte size of a declared type (for `LEN(var)`
    /// and direct `GET`/`PUT` serialization): INTEGER=2, LONG=4, SINGLE=4,
    /// DOUBLE=8, STRING*n=n, TYPE=sum of field packed sizes.
    pub fn packed_size(&self, ty: &TypeRef) -> usize {
        match ty {
            TypeRef::Integer => 2,
            TypeRef::Long | TypeRef::Single => 4,
            TypeRef::Double => 8,
            TypeRef::FixedString(w) => *w,
            TypeRef::Record(name) => self
                .records
                .get(normalized(name))
                .map(|r| r.fields.iter().map(|(_, f)| self.packed_size(&f.ty)).sum())
                .unwrap_or(0),
        }
    }

    /// Look up a variable's declared type, preferring the current scope.
    pub fn typed_var(&self, scope: &Scope, name: &str) -> Option<&TypeRef> {
        let upper = name.to_uppercase();
        if let Scope::Proc(p) = scope {
            if let Some(t) = self.typed_vars.get(&(scope.clone(), upper.clone())) {
                return Some(t);
            }
            if !self.shares(p, &upper, false) {
                return None;
            }
        }
        self.typed_vars.get(&(Scope::Module, upper))
    }

    /// Look up an array's declared element type, preferring the current scope.
    pub fn typed_array(&self, scope: &Scope, name: &str) -> Option<&TypeRef> {
        let upper = name.to_uppercase();
        if let Scope::Proc(p) = scope {
            if let Some(t) = self.typed_arrays.get(&(scope.clone(), upper.clone())) {
                return Some(t);
            }
            if !self.shares(p, &upper, true) {
                return None;
            }
        }
        self.typed_arrays.get(&(Scope::Module, upper))
    }

    /// Look up a typed variable declared in exactly `scope`, with no fallback.
    ///
    /// Codegen uses this to tell a procedure-local record from a module-level
    /// one it merely refers to, which decides frame slot versus `.bss`.
    pub fn typed_var_in(&self, scope: &Scope, name: &str) -> Option<&TypeRef> {
        self.typed_vars.get(&(scope.clone(), name.to_uppercase()))
    }

    /// Look up an array visible from `scope`: a procedure's own, or a
    /// module-level one it shares.
    pub fn lookup_array(&self, scope: &Scope, name: &str) -> Option<&ArrayInfo> {
        if let Scope::Proc(p) = scope {
            if let Some(info) = self.arrays.get(&(scope.clone(), name.to_string())) {
                return Some(info);
            }
            if !self.shares(p, name, true) {
                return None;
            }
        }
        self.arrays.get(&(Scope::Module, name.to_string()))
    }
}

/// A problem found in the program.
#[derive(Debug, Clone)]
pub struct Diagnostic {
    /// Source line, or 0 when unknown.
    pub line: u32,
    pub message: String,
    /// Optional follow-up line, e.g. a spelling suggestion.
    pub note: Option<String>,
    /// Worth saying, but the program is still compiled.
    pub warning: bool,
}

/// Analyze a program: collect its symbols, resolve `A(1)`, and report problems.
///
/// The program is taken by `&mut` because of the middle step. `A(1)` is either
/// an array element or a call, and only the finished symbol table can say
/// which. The parser used to guess from the DIM statements it had read so far,
/// which meant the same source produced a different AST depending on whether
/// its DIM came earlier or later in the file, and ignored scope entirely.
pub fn analyze(program: &mut Program, checks: bool) -> (Symbols, Vec<Diagnostic>) {
    apply_default_types(program);

    let mut a = Analyzer {
        checks,
        ..Default::default()
    };
    walk_stmts(&program.statements, &mut |stmt| {
        if let StmtKind::Erase(names) = &stmt.kind {
            a.erased.extend(names.iter().cloned());
        }
    });
    a.collect(&program.statements, &Scope::Module);
    a.check_name_collisions();
    a.check_return_has_a_gosub(&program.statements);
    a.check_resume_has_a_handler(&program.statements);
    a.resolve_array_accesses(&mut program.statements, &Scope::Module);
    a.check(&program.statements, &Scope::Module);
    (a.symbols, a.diagnostics)
}

/// Call `f` for every statement in `stmts`, nested bodies included.
pub(crate) fn walk_stmts<'a>(stmts: &'a [Stmt], f: &mut impl FnMut(&'a Stmt)) {
    for stmt in stmts {
        f(stmt);
        for body in child_bodies(stmt) {
            walk_stmts(body, f);
        }
    }
}

/// Apply `f` to every expression directly held by `stmt` (read-only).
///
/// Deliberately exhaustive, mirroring `for_each_expr_mut`, so callers can
/// inspect expressions without cloning statements.
pub(crate) fn for_each_expr<'a>(stmt: &'a Stmt, f: &mut impl FnMut(&'a Expr)) {
    fn lvalue<'a>(lv: &'a LValue, f: &mut impl FnMut(&'a Expr)) {
        if let Some(indices) = &lv.indices {
            indices.iter().for_each(&mut *f);
        }
    }

    match &stmt.kind {
        StmtKind::Let { indices, value, .. } => {
            if let Some(indices) = indices {
                indices.iter().for_each(&mut *f);
            }
            f(value);
        }
        StmtKind::Print {
            file_num,
            items,
            using,
            ..
        } => {
            file_num.iter().for_each(&mut *f);
            using.iter().for_each(&mut *f);
            for item in items {
                if let PrintItem::Expr(e) = item {
                    f(e);
                }
            }
        }
        StmtKind::Input { vars, file_num, .. } => {
            file_num.iter().for_each(&mut *f);
            vars.iter().for_each(|v| lvalue(v, f));
        }
        StmtKind::LineInput { var, file_num, .. } => {
            file_num.iter().for_each(&mut *f);
            lvalue(var, f);
        }
        StmtKind::If { condition, .. } => f(condition),
        StmtKind::For {
            start, end, step, ..
        } => {
            f(start);
            f(end);
            step.iter().for_each(&mut *f);
        }
        StmtKind::While { condition, .. } => f(condition),
        StmtKind::DoLoop { condition, .. } => condition.iter().for_each(&mut *f),
        StmtKind::OnGoto { expr, .. } | StmtKind::OnGosub { expr, .. } => f(expr),
        StmtKind::Dim { decls, .. } | StmtKind::Redim { decls, .. } => {
            for d in decls {
                if let Some(dims) = &d.dimensions {
                    dims.iter().for_each(&mut *f);
                }
                d.lowers.iter().flatten().for_each(&mut *f);
            }
        }
        StmtKind::Call { args, .. } => args.iter().for_each(&mut *f),
        StmtKind::MidAssign {
            target,
            start,
            len,
            value,
        } => {
            lvalue(target, f);
            f(start);
            len.iter().for_each(&mut *f);
            f(value);
        }
        StmtKind::Swap(a, b) => {
            lvalue(a, f);
            lvalue(b, f);
        }
        StmtKind::Locate { row, col, extra } => {
            row.iter().for_each(&mut *f);
            col.iter().for_each(&mut *f);
            extra.iter().for_each(&mut *f);
        }
        StmtKind::Cls(mode) => mode.iter().for_each(&mut *f),
        StmtKind::Clear(args) => args.iter().for_each(&mut *f),
        StmtKind::Color { fg, bg } => {
            fg.iter().for_each(&mut *f);
            bg.iter().for_each(&mut *f);
        }
        StmtKind::Randomize(seed) => seed.iter().for_each(&mut *f),
        StmtKind::Kill(p)
        | StmtKind::Mkdir(p)
        | StmtKind::Rmdir(p)
        | StmtKind::Chdir(p)
        | StmtKind::Environ(p) => f(p),
        StmtKind::Name { old, new } => {
            f(old);
            f(new);
        }
        StmtKind::Shell(cmd) => cmd.iter().for_each(&mut *f),
        StmtKind::Sleep(secs) => secs.iter().for_each(&mut *f),
        StmtKind::RaiseError(e) => f(e),
        StmtKind::OnError(_) | StmtKind::Resume(_) => {}
        StmtKind::Const { value, .. } => f(value),
        StmtKind::FieldAssign { target, value } => {
            lvalue(target, f);
            f(value);
        }
        StmtKind::Read(vars) => vars.iter().for_each(|v| lvalue(v, f)),
        StmtKind::SelectCase { expr, cases } => {
            f(expr);
            for (clauses, _) in cases {
                for clause in clauses.iter().flatten() {
                    match clause {
                        CaseClause::Value(e) | CaseClause::Compare(_, e) => f(e),
                        CaseClause::Range(lo, hi) => {
                            f(lo);
                            f(hi);
                        }
                    }
                }
            }
        }
        StmtKind::Open {
            filename,
            file_num,
            reclen,
            ..
        } => {
            f(filename);
            f(file_num);
            reclen.iter().for_each(&mut *f);
        }
        StmtKind::Close(file_nums) => file_nums.iter().for_each(&mut *f),
        StmtKind::Width { file_num, width } => {
            file_num.iter().for_each(&mut *f);
            f(width);
        }
        StmtKind::Field { file_num, fields } => {
            f(file_num);
            for slice in fields {
                f(&slice.width);
                lvalue(&slice.target, f);
            }
        }
        StmtKind::SetField { target, value, .. } => {
            lvalue(target, f);
            f(value);
        }
        StmtKind::GetPut {
            file_num,
            record,
            target,
            ..
        } => {
            f(file_num);
            record.iter().for_each(&mut *f);
            if let Some(t) = target {
                lvalue(t, f);
            }
        }
        StmtKind::Seek { file_num, pos } => {
            f(file_num);
            f(pos);
        }
        StmtKind::Lock {
            file_num, range, ..
        } => {
            f(file_num);
            if let Some((start, end)) = range {
                f(start);
                end.iter().for_each(&mut *f);
            }
        }
        StmtKind::Label(_)
        | StmtKind::LabelName(_)
        | StmtKind::Goto(_)
        | StmtKind::Gosub(_)
        | StmtKind::Return(_)
        | StmtKind::Sub { .. }
        | StmtKind::Function { .. }
        | StmtKind::ExitLoop { .. }
        | StmtKind::ExitProc
        | StmtKind::OptionBase(_)
        | StmtKind::TypeDef { .. }
        | StmtKind::DefType { .. }
        | StmtKind::Beep
        | StmtKind::Erase(_)
        | StmtKind::Data(_)
        | StmtKind::Shared(_)
        | StmtKind::Static(_)
        | StmtKind::Declare { .. }
        | StmtKind::Restore(_)
        | StmtKind::End
        | StmtKind::Stop => {}
    }
}

/// Apply `f` to every expression directly held by `stmt`, in place.
///
/// Deliberately exhaustive, with no wildcard arm: this is the single place that
/// knows where a statement keeps its expressions, so a new `StmtKind` that
/// carries one must fail to compile here rather than be silently skipped.
/// Nested statement bodies are *not* visited -- the caller walks those itself,
/// because it has to change scope on the way in.
pub(crate) fn for_each_expr_mut(stmt: &mut Stmt, f: &mut impl FnMut(&mut Expr)) {
    /// Every expression an assignment target can hold: its subscripts.
    fn lvalue(lv: &mut LValue, f: &mut impl FnMut(&mut Expr)) {
        if let Some(indices) = &mut lv.indices {
            indices.iter_mut().for_each(&mut *f);
        }
    }

    match &mut stmt.kind {
        StmtKind::Let { indices, value, .. } => {
            if let Some(indices) = indices {
                indices.iter_mut().for_each(&mut *f);
            }
            f(value);
        }
        StmtKind::Print {
            file_num,
            items,
            using,
            ..
        } => {
            file_num.iter_mut().for_each(&mut *f);
            using.iter_mut().for_each(&mut *f);
            for item in items {
                if let PrintItem::Expr(e) = item {
                    f(e);
                }
            }
        }
        StmtKind::Input { vars, file_num, .. } => {
            file_num.iter_mut().for_each(&mut *f);
            vars.iter_mut().for_each(|v| lvalue(v, f));
        }
        StmtKind::LineInput { var, file_num, .. } => {
            file_num.iter_mut().for_each(&mut *f);
            lvalue(var, f);
        }
        StmtKind::If { condition, .. } => f(condition),
        StmtKind::For {
            start, end, step, ..
        } => {
            f(start);
            f(end);
            step.iter_mut().for_each(&mut *f);
        }
        StmtKind::While { condition, .. } => f(condition),
        StmtKind::DoLoop { condition, .. } => condition.iter_mut().for_each(&mut *f),
        StmtKind::OnGoto { expr, .. } | StmtKind::OnGosub { expr, .. } => f(expr),
        StmtKind::Dim { decls, .. } | StmtKind::Redim { decls, .. } => {
            for d in decls {
                if let Some(dims) = &mut d.dimensions {
                    dims.iter_mut().for_each(&mut *f);
                }
                d.lowers.iter_mut().flatten().for_each(&mut *f);
            }
        }
        StmtKind::Call { args, .. } => args.iter_mut().for_each(&mut *f),
        StmtKind::MidAssign {
            target,
            start,
            len,
            value,
        } => {
            lvalue(target, f);
            f(start);
            len.iter_mut().for_each(&mut *f);
            f(value);
        }
        StmtKind::Swap(a, b) => {
            lvalue(a, f);
            lvalue(b, f);
        }
        StmtKind::Locate { row, col, extra } => {
            row.iter_mut().for_each(&mut *f);
            col.iter_mut().for_each(&mut *f);
            extra.iter_mut().for_each(&mut *f);
        }
        StmtKind::Cls(mode) => mode.iter_mut().for_each(&mut *f),
        StmtKind::Clear(args) => args.iter_mut().for_each(&mut *f),
        StmtKind::Color { fg, bg } => {
            fg.iter_mut().for_each(&mut *f);
            bg.iter_mut().for_each(&mut *f);
        }
        StmtKind::Randomize(seed) => seed.iter_mut().for_each(&mut *f),
        StmtKind::Kill(p)
        | StmtKind::Mkdir(p)
        | StmtKind::Rmdir(p)
        | StmtKind::Chdir(p)
        | StmtKind::Environ(p) => f(p),
        StmtKind::Name { old, new } => {
            f(old);
            f(new);
        }
        StmtKind::Shell(cmd) => cmd.iter_mut().for_each(&mut *f),
        StmtKind::Sleep(secs) => secs.iter_mut().for_each(&mut *f),
        StmtKind::RaiseError(e) => f(e),
        StmtKind::OnError(_) | StmtKind::Resume(_) => {}
        StmtKind::Const { value, .. } => f(value),
        StmtKind::FieldAssign { target, value } => {
            lvalue(target, f);
            f(value);
        }
        StmtKind::Read(vars) => vars.iter_mut().for_each(|v| lvalue(v, f)),
        StmtKind::SelectCase { expr, cases } => {
            f(expr);
            for (clauses, _) in cases {
                for clause in clauses.iter_mut().flatten() {
                    match clause {
                        CaseClause::Value(e) | CaseClause::Compare(_, e) => f(e),
                        CaseClause::Range(lo, hi) => {
                            f(lo);
                            f(hi);
                        }
                    }
                }
            }
        }
        StmtKind::Open {
            filename,
            file_num,
            reclen,
            ..
        } => {
            f(filename);
            f(file_num);
            reclen.iter_mut().for_each(&mut *f);
        }
        StmtKind::Close(file_nums) => file_nums.iter_mut().for_each(&mut *f),
        StmtKind::Width { file_num, width } => {
            file_num.iter_mut().for_each(&mut *f);
            f(width);
        }
        StmtKind::Field { file_num, fields } => {
            f(file_num);
            for slice in fields {
                f(&mut slice.width);
                lvalue(&mut slice.target, f);
            }
        }
        StmtKind::SetField { target, value, .. } => {
            lvalue(target, f);
            f(value);
        }
        StmtKind::GetPut {
            file_num,
            record,
            target,
            ..
        } => {
            f(file_num);
            record.iter_mut().for_each(&mut *f);
            if let Some(t) = target {
                lvalue(t, f);
            }
        }
        StmtKind::Seek { file_num, pos } => {
            f(file_num);
            f(pos);
        }
        StmtKind::Lock {
            file_num, range, ..
        } => {
            f(file_num);
            if let Some((start, end)) = range {
                f(start);
                end.iter_mut().for_each(&mut *f);
            }
        }
        // Statements that hold no expression of their own. Listed rather than
        // matched with a wildcard so that a new variant carrying one is a
        // compile error here.
        StmtKind::Label(_)
        | StmtKind::LabelName(_)
        | StmtKind::Goto(_)
        | StmtKind::Gosub(_)
        | StmtKind::Return(_)
        | StmtKind::Sub { .. }
        | StmtKind::Function { .. }
        | StmtKind::ExitLoop { .. }
        | StmtKind::ExitProc
        | StmtKind::OptionBase(_)
        | StmtKind::TypeDef { .. }
        | StmtKind::DefType { .. }
        | StmtKind::Beep
        | StmtKind::Erase(_)
        | StmtKind::Data(_)
        | StmtKind::Shared(_)
        | StmtKind::Static(_)
        | StmtKind::Declare { .. }
        | StmtKind::Restore(_)
        | StmtKind::End
        | StmtKind::Stop => {}
    }
}

#[derive(Default)]
struct Analyzer {
    symbols: Symbols,
    /// Arrays the program ERASEs somewhere, which may therefore be DIMed again.
    erased: HashSet<String>,
    diagnostics: Vec<Diagnostic>,
    /// Enclosing loops, innermost last: true for FOR, false for WHILE/DO.
    loops: Vec<bool>,
    /// Whether the walk is currently inside a procedure body.
    in_proc: bool,
    /// Whether runtime checks are compiled in (false under `--unsafe`).
    checks: bool,
    /// Whether an OPTION BASE has already been seen.
    seen_option_base: bool,
    /// Set by `const_eval` when a fold failed because the value overflowed its
    /// type, so the caller can say so rather than "not constant".
    fold_overflowed: std::cell::Cell<bool>,
    /// Array parameters, (procedure, name), that the body never subscripts,
    /// so whose number of dimensions no call can be checked against.
    unranked_array_params: HashSet<(String, String)>,
}

impl Analyzer {
    pub(super) fn error(&mut self, line: u32, message: impl Into<String>) {
        self.diagnostics.push(Diagnostic {
            line,
            message: message.into(),
            note: None,
            warning: false,
        });
    }

    pub(super) fn error_with_note(
        &mut self,
        line: u32,
        message: impl Into<String>,
        note: impl Into<String>,
    ) {
        self.diagnostics.push(Diagnostic {
            line,
            message: message.into(),
            note: Some(note.into()),
            warning: false,
        });
    }

    pub(super) fn warning_with_note(
        &mut self,
        line: u32,
        message: impl Into<String>,
        note: impl Into<String>,
    ) {
        self.diagnostics.push(Diagnostic {
            line,
            message: message.into(),
            note: Some(note.into()),
            warning: true,
        });
    }

    // Pass 1: collect declarations
}

fn op_name(op: BinaryOp) -> &'static str {
    match op {
        BinaryOp::Add => "+",
        BinaryOp::Sub => "-",
        BinaryOp::Mul => "*",
        BinaryOp::Div => "/",
        BinaryOp::IntDiv => "\\",
        BinaryOp::Mod => "MOD",
        BinaryOp::Eqv => "EQV",
        BinaryOp::Imp => "IMP",
        BinaryOp::Pow => "^",
        BinaryOp::Eq => "=",
        BinaryOp::Ne => "<>",
        BinaryOp::Lt => "<",
        BinaryOp::Gt => ">",
        BinaryOp::Le => "<=",
        BinaryOp::Ge => ">=",
        BinaryOp::And => "AND",
        BinaryOp::Or => "OR",
        BinaryOp::Xor => "XOR",
    }
}

/// Split a field-access expression into its base variable and field path.
/// Rebuild an assignment target as the expression that reads it.
///
/// Lets one set of checks serve both sides: `A(I).X` as a target and as a
/// value are the same access, and only one of them had ever been checked.
fn lvalue_as_expr(target: &LValue) -> Expr {
    let mut e = match &target.indices {
        Some(indices) => Expr::ArrayAccess {
            name: target.name.clone(),
            indices: indices.clone(),
        },
        None => Expr::Variable(target.name.clone()),
    };
    for field in &target.fields {
        e = Expr::Field {
            base: Box::new(e),
            field: field.clone(),
        };
    }
    e
}

/// Split a field-access expression into its base name, whether the base is
/// an indexed array element, and its field path.
fn flatten_field_path_kind(expr: &Expr) -> Option<(String, bool, Vec<String>)> {
    let mut fields = Vec::new();
    let mut cur = expr;
    loop {
        match cur {
            Expr::Field { base, field } => {
                fields.push(field.clone());
                cur = base;
            }
            Expr::Variable(name) => {
                fields.reverse();
                return Some((name.clone(), false, fields));
            }
            Expr::ArrayAccess { name, .. } | Expr::FnCall { name, .. } => {
                fields.reverse();
                return Some((name.clone(), true, fields));
            }
            _ => return None,
        }
    }
}

/// Statement keywords, so that a misspelling suggests the keyword rather than
/// only user-defined names.
const STATEMENT_KEYWORDS: &[&str] = &[
    "PRINT", "INPUT", "LET", "DIM", "IF", "FOR", "NEXT", "WHILE", "WEND", "GOTO", "GOSUB",
    "RETURN", "SUB", "FUNCTION", "SELECT", "CASE", "READ", "DATA", "RESTORE", "CLS", "OPEN",
    "CLOSE", "END", "STOP",
];

/// Nearest known name within a small edit distance, for "did you mean".
fn closest<'a>(name: &str, known: &[&'a str]) -> Option<&'a str> {
    // Allow a little more slack for longer names, but never so much that
    // unrelated identifiers match.
    let budget = match name.len() {
        0..=3 => 1,
        4..=6 => 2,
        _ => 3,
    };
    known
        .iter()
        .map(|k| (*k, edit_distance(name, k)))
        .filter(|(k, d)| *d <= budget && *k != name)
        .min_by_key(|(_, d)| *d)
        .map(|(k, _)| k)
}

/// Levenshtein distance.
fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0usize; b.len() + 1];
    for i in 1..=a.len() {
        cur[0] = i;
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// How many subscripts `body` gives `name` the first time it subscripts it.
///
/// An array parameter (`A()`) does not declare its dimensions, so its uses
/// say: QuickBASIC infers them the same way.
fn subscript_count(body: &[Stmt], name: &str) -> Option<usize> {
    fn in_expr(e: &Expr, name: &str) -> Option<usize> {
        match e {
            Expr::ArrayAccess { name: n, indices }
            | Expr::FnCall {
                name: n,
                args: indices,
            } if n.eq_ignore_ascii_case(name) && !indices.is_empty() => Some(indices.len()),
            Expr::ArrayAccess { indices, .. } | Expr::FnCall { args: indices, .. } => {
                indices.iter().find_map(|i| in_expr(i, name))
            }
            Expr::Binary { left, right, .. } => {
                in_expr(left, name).or_else(|| in_expr(right, name))
            }
            Expr::Unary { operand, .. } | Expr::Paren(operand) => in_expr(operand, name),
            Expr::Field { base, .. } => in_expr(base, name),
            Expr::Literal(_) | Expr::Variable(_) => None,
        }
    }
    fn in_lvalue(lv: &LValue, name: &str) -> Option<usize> {
        match &lv.indices {
            Some(ix) if lv.name.eq_ignore_ascii_case(name) => Some(ix.len()),
            _ => None,
        }
    }
    let mut found = None;
    walk_stmts(body, &mut |stmt| {
        if found.is_some() {
            return;
        }
        found = match &stmt.kind {
            StmtKind::Let {
                name: n,
                indices: Some(ix),
                ..
            } if n.eq_ignore_ascii_case(name) => Some(ix.len()),
            StmtKind::Input { vars, .. } | StmtKind::Read(vars) => {
                vars.iter().find_map(|v| in_lvalue(v, name))
            }
            StmtKind::LineInput { var, .. } => in_lvalue(var, name),
            StmtKind::Swap(a, b) => in_lvalue(a, name).or_else(|| in_lvalue(b, name)),
            _ => None,
        };
        if found.is_none() {
            for_each_expr(stmt, &mut |e| {
                if found.is_none() {
                    found = in_expr(e, name);
                }
            });
        }
    });
    found
}

/// The declared-type form of the type a name's suffix gives it.
fn suffix_type(name: &str) -> TypeRef {
    match DataType::from_suffix(name) {
        DataType::Integer => TypeRef::Integer,
        DataType::Long => TypeRef::Long,
        DataType::Single => TypeRef::Single,
        DataType::Double => TypeRef::Double,
        // Width 0: a plain string, as `TypeRef::FixedString` documents.
        DataType::String => TypeRef::FixedString(0),
    }
}

/// Whether two array element types match exactly (records case-insensitively,
/// fixed-length strings by exact width).
fn same_type_ref(a: &TypeRef, b: &TypeRef) -> bool {
    match (a, b) {
        (TypeRef::Record(x), TypeRef::Record(y)) => x.eq_ignore_ascii_case(y),
        _ => a == b,
    }
}

/// Whether SWAP may exchange values of these two types: the same type, with
/// every string alike whatever its width, and records alike by TYPE.
fn same_swap_type(a: &TypeRef, b: &TypeRef) -> bool {
    match (a, b) {
        (TypeRef::FixedString(_), TypeRef::FixedString(_)) => true,
        (TypeRef::Record(x), TypeRef::Record(y)) => x.eq_ignore_ascii_case(y),
        _ => a == b,
    }
}

/// A declared type in words, for diagnostics: "an INTEGER", "a TYPE R record".
fn describe_type(ty: &TypeRef) -> String {
    match ty {
        TypeRef::Record(r) => format!("a TYPE {} record", r.to_uppercase()),
        t => type_name(DataType::from_type_ref(t)).to_string(),
    }
}

/// An assignment target as the program wrote it, near enough to recognise:
/// `A(...)` for an element, with any field path.
fn lvalue_text(target: &LValue) -> String {
    let mut text = target.name.clone();
    if target.indices.is_some() {
        text.push_str("(...)");
    }
    for field in &target.fields {
        text.push('.');
        text.push_str(field);
    }
    text
}

/// The BASIC name of a numeric or string type, for diagnostics.
fn type_name(t: DataType) -> &'static str {
    match t {
        DataType::Integer => "an INTEGER",
        DataType::Long => "a LONG",
        DataType::Single => "a SINGLE",
        DataType::Double => "a DOUBLE",
        DataType::String => "a STRING",
    }
}
