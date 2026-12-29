//! BASIC AST definitions, parse errors, and token helpers

// Copyright (c) 2025-2026 Jeff Garzik
// SPDX-License-Identifier: MIT

use crate::lexer::{DataTypeWord, Token};

// AST Definitions

#[derive(Debug, Clone)]
pub struct Program {
    pub statements: Vec<Stmt>,
}

/// Which loop construct an `EXIT` statement leaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoopKind {
    For,
    Do,
    While,
}

/// A statement together with the source line it started on.
///
/// The line is recorded once, at the statement level: BASIC is line-oriented,
/// so that is the resolution diagnostics actually need, and it avoids threading
/// spans through every token and expression.
#[derive(Debug, Clone)]
pub struct Stmt {
    pub line: u32,
    pub kind: StmtKind,
}

#[derive(Debug, Clone)]
pub enum StmtKind {
    Label(u32), // Line number label
    /// A named label definition (`Retry:`), usable as a GOTO/GOSUB target.
    LabelName(String),
    Let {
        name: String,
        indices: Option<Vec<Expr>>, // For array assignment
        value: Expr,
    },
    Print {
        /// `PRINT #n` writes to a file; `None` is the console, which the
        /// runtime reaches as file handle 0.
        file_num: Option<Expr>,
        items: Vec<PrintItem>,
        newline: bool,
        /// PRINT USING format string, when one was given.
        using: Option<Expr>,
        /// True for WRITE: values are comma-separated and strings quoted.
        write: bool,
    },
    Input {
        prompt: Option<String>,
        /// Whether to print `? ` after the prompt.
        ///
        /// GW-BASIC decides this by the separator: `INPUT "p"; A` prints `p? `
        /// and `INPUT "p", A` prints `p` alone, while a promptless `INPUT A`
        /// prints just `? `. The parser used to accept either separator and
        /// discard which, so no form ever printed a question mark.
        query: bool,
        vars: Vec<LValue>,
        /// `INPUT #n` reads from a file; `None` is the console.
        file_num: Option<Expr>,
    },
    LineInput {
        prompt: Option<String>,
        var: LValue,
        /// `LINE INPUT #n, Var$` reads a whole line from a file.
        file_num: Option<Expr>,
    },
    If {
        condition: Expr,
        then_branch: Vec<Stmt>,
        else_branch: Option<Vec<Stmt>>,
    },
    For {
        var: String,
        start: Expr,
        end: Expr,
        step: Option<Expr>,
        body: Vec<Stmt>,
    },
    While {
        condition: Expr,
        body: Vec<Stmt>,
    },
    DoLoop {
        condition: Option<Expr>,
        cond_at_start: bool,
        is_until: bool,
        body: Vec<Stmt>,
    },
    Goto(GotoTarget),
    Gosub(GotoTarget),
    /// `RETURN`, or GW-BASIC's `RETURN line`: leave the subroutine for that
    /// line rather than for the statement after the GOSUB.
    Return(Option<GotoTarget>),
    OnGoto {
        expr: Expr,
        targets: Vec<GotoTarget>,
    },
    /// `ON expr GOSUB t1, t2, ...` -- call the nth subroutine.
    ///
    /// Separate from `OnGoto` rather than a flag on it, because the generated
    /// code differs in more than the jump: there is a return address to push,
    /// and it must *not* be pushed when the selector matches nothing.
    OnGosub {
        expr: Expr,
        targets: Vec<GotoTarget>,
    },
    Dim {
        decls: Vec<Declarator>,
        /// `DIM SHARED`: visible inside every SUB and FUNCTION.
        shared: bool,
    },
    /// `DECLARE SUB|FUNCTION name(params) [AS T]` -- checked against the
    /// definition, and otherwise nothing.
    Declare {
        name: String,
        is_function: bool,
        params: Vec<Param>,
        ret_ty: Option<TypeRef>,
    },
    /// `SHARED a, b(), c AS T` -- inside a procedure, use these module-level
    /// names rather than locals of the same names.
    Shared(Vec<ScopeItem>),
    /// `STATIC a, b(), c AS T` -- inside a procedure, locals that keep their
    /// values between calls.
    Static(Vec<ScopeItem>),
    /// `REDIM [PRESERVE] A(bounds)` -- resize an existing array.
    Redim {
        decls: Vec<Declarator>,
        /// Keep the existing contents (only the last dimension may change).
        preserve: bool,
    },
    Sub {
        name: String,
        params: Vec<Param>,
        body: Vec<Stmt>,
        /// `SUB name STATIC`: every local keeps its value between calls.
        is_static: bool,
    },
    Function {
        name: String,
        params: Vec<Param>,
        /// Result type from an `AS` clause, when one was given; otherwise the
        /// type comes from the name's suffix.
        ret_ty: Option<TypeRef>,
        body: Vec<Stmt>,
        /// `FUNCTION name STATIC`, as for a SUB.
        is_static: bool,
        /// Written as `DEF FN`, which is part of the module: it sees every
        /// module-level name, where a FUNCTION sees only what is shared.
        def_fn: bool,
    },
    Call {
        name: String,
        args: Vec<Expr>,
    },
    /// `MID$(s, start [, len]) = value` -- overwrite characters in place.
    MidAssign {
        target: LValue,
        start: Expr,
        len: Option<Expr>,
        value: Expr,
    },
    /// `SWAP a, b` -- exchange two values of the same type class.
    Swap(LValue, LValue),
    /// `CONST N = expr` -- a compile-time constant.
    Const {
        name: String,
        value: Expr,
    },
    /// `EXIT FOR` / `EXIT DO` / `EXIT WHILE` -- leave the innermost matching loop.
    ExitLoop(LoopKind),
    /// `EXIT SUB` / `EXIT FUNCTION` -- return from the current procedure.
    ExitProc,
    /// `OPTION BASE 0|1` -- lowest subscript for arrays declared after it.
    OptionBase(i64),
    /// `TYPE name ... END TYPE` -- a user-defined record type.
    TypeDef {
        name: String,
        fields: Vec<FieldDecl>,
    },
    /// `v.field = value` -- assign to a record field.
    FieldAssign {
        target: LValue,
        value: Expr,
    },
    Data(Vec<DataItem>),
    Read(Vec<LValue>),
    /// `DEFINT A-Z` and friends -- the default type for unsuffixed names whose
    /// first letter falls in one of the ranges.
    ///
    /// Held as (first, last) inclusive letter pairs, already upper-cased.
    DefType {
        ty: DataType,
        ranges: Vec<(char, char)>,
    },
    /// `BEEP` -- ring the terminal bell.
    Beep,
    /// `ERASE a, b` -- release arrays so they can be dimensioned again.
    Erase(Vec<String>),
    /// `ERROR n` -- raise the error GW-BASIC numbers `n`.
    RaiseError(Expr),
    /// `ON ERROR GOTO n` -- install an error handler; `None` is `GOTO 0`,
    /// which removes it and puts the fatal path back.
    OnError(Option<GotoTarget>),
    /// `RESUME`, `RESUME NEXT`, `RESUME n` -- return from a handler.
    Resume(ResumeTarget),
    /// `LOCATE [row][, [col][, [cursor][, [start][, stop]]]]` -- move cursor.
    /// Cursor shape arguments (3rd..5th) are accepted for compatibility.
    Locate {
        row: Option<Expr>,
        col: Option<Expr>,
        extra: Vec<Expr>,
    },
    /// `COLOR fg[, bg]` -- set the text colours.
    Color {
        fg: Option<Expr>,
        bg: Option<Expr>,
    },
    /// `RANDOMIZE [expr]` -- reseed the random number generator.
    ///
    /// GW-BASIC prompts for a seed when none is given; a compiled program has
    /// nobody to prompt, so `None` means "seed from the clock".
    Randomize(Option<Expr>),
    /// `KILL path$`: delete a file.
    Kill(Expr),
    /// `NAME old$ AS new$`: rename or move a file.
    Name {
        old: Expr,
        new: Expr,
    },
    /// `MKDIR path$`: create a directory.
    Mkdir(Expr),
    /// `RMDIR path$`: remove an empty directory.
    Rmdir(Expr),
    /// `CHDIR path$`: change the current working directory.
    Chdir(Expr),
    /// `ENVIRON "KEY=VALUE"`: set or clear an environment variable.
    Environ(Expr),
    /// `SHELL [cmd$]`: run a command (or default shell) in a subshell.
    Shell(Option<Expr>),
    /// `SLEEP [secs]`: pause for `secs` seconds, or wait for input if omitted.
    Sleep(Option<Expr>),
    Restore(Option<GotoTarget>),
    /// `CLS [0|1|2]`: clear the screen (optional mode accepted for compatibility).
    Cls(Option<Expr>),
    /// `CLEAR [, [mem][, stack]]`: reset module variables/arrays, close open
    /// files, and RESTORE DATA. Optional memory/stack args are evaluated and
    /// ignored for GW-BASIC/Color BASIC compatibility.
    Clear(Vec<Expr>),
    SelectCase {
        expr: Expr,
        /// `None` marks `CASE ELSE`; otherwise the alternatives, any of which
        /// may match.
        cases: Vec<(Option<Vec<CaseClause>>, Vec<Stmt>)>,
    },
    End,
    Stop,
    // File I/O
    Open {
        filename: Expr,
        mode: FileMode,
        file_num: Expr,
        /// `LEN = n` on a `FOR RANDOM` open; the record length in bytes.
        /// `None` takes GW-BASIC's default of 128.
        reclen: Option<Expr>,
    },
    /// `CLOSE #n [, #m]...`, or bare `CLOSE` (an empty list) to close every
    /// open file.
    Close(Vec<Expr>),
    /// `WIDTH w` for the console, or `WIDTH #n, w` for a file.
    Width {
        file_num: Option<Expr>,
        width: Expr,
    },
    /// `FIELD #n, w AS v$, ...` -- name slices of a random file's record buffer.
    ///
    /// Each target is bound to (buffer + offset, width) rather than to a copy,
    /// so `GET` refreshes every field variable at once and `LSET`/`RSET` write
    /// straight into the buffer that `PUT` will emit.
    Field {
        file_num: Expr,
        fields: Vec<FieldSlice>,
    },
    /// `LSET v$ = expr` / `RSET v$ = expr` -- overwrite a field in place,
    /// padding with spaces to the field's width.
    SetField {
        target: LValue,
        value: Expr,
        /// `RSET` right-justifies; `LSET` left-justifies.
        right: bool,
    },
    /// `GET #n[, rec][, var]` / `PUT #n[, rec][, var]` -- move one record or
    /// variable between the file and memory. Without a record/byte position
    /// the next one is used.
    GetPut {
        file_num: Expr,
        record: Option<Expr>,
        target: Option<LValue>,
        is_put: bool,
    },
    /// `SEEK #n, pos` -- position a file at 1-based record (RANDOM) or byte.
    Seek {
        file_num: Expr,
        pos: Expr,
    },
    /// `LOCK`/`UNLOCK #n[, start [TO end]]` -- advisory record locking.
    Lock {
        file_num: Expr,
        /// `None` locks the whole file.
        range: Option<(Expr, Option<Expr>)>,
        is_unlock: bool,
    },
}

/// One `w AS v$` clause of a FIELD statement.
#[derive(Debug, Clone)]
pub struct FieldSlice {
    pub width: Expr,
    pub target: LValue,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FileMode {
    Input,
    Output,
    Append,
    Random,
    Binary,
}

#[derive(Debug, Clone)]
pub enum PrintItem {
    Expr(Expr),
    Tab,   // comma = tab to next zone
    Empty, // semicolon = no separator
}

/// A declared type: one of the built-ins, or a user-defined record.
#[derive(Debug, Clone, PartialEq)]
pub enum TypeRef {
    Integer,
    Long,
    Single,
    Double,
    /// `STRING * n` -- a fixed-length string. Width 0 is a plain `AS STRING`:
    /// a variable-length string, exactly what a `$` suffix makes, which is the
    /// convention codegen's `type_ref_of` already used for a `$` name. No
    /// declared width is ever 0, so the two cannot be confused.
    FixedString(usize),
    /// A user-defined TYPE, by name.
    Record(String),
}

/// One alternative within a `CASE`.
#[derive(Debug, Clone)]
pub enum CaseClause {
    /// `CASE 1`
    Value(Expr),
    /// `CASE 1 TO 10`, inclusive at both ends
    Range(Expr, Expr),
    /// `CASE IS > 100`
    Compare(BinaryOp, Expr),
}

/// One declarator in a `DIM` or `REDIM` list.
///
/// A single statement may mix forms -- `DIM A(3), B AS INTEGER` -- so the
/// list is heterogeneous rather than the parser bailing out to a different
/// statement the moment it sees `AS`.
#[derive(Debug, Clone)]
pub struct Declarator {
    pub name: String,
    /// Array bounds, when this declares an array: each dimension's upper bound.
    pub dimensions: Option<Vec<Expr>>,
    /// Each dimension's lower bound, when written (`DIM A(1 TO 10)`); without
    /// one it is the OPTION BASE. As long as `dimensions`, or empty.
    pub lowers: Vec<Option<Expr>>,
    /// Declared type from an `AS` clause.
    pub ty: Option<TypeRef>,
}

/// One name in a SHARED or STATIC statement.
#[derive(Debug, Clone)]
pub struct ScopeItem {
    pub name: String,
    /// Written `name()`: the array of that name, not the scalar.
    pub array: bool,
    /// An `AS` clause, when one was given.
    pub ty: Option<TypeRef>,
}

/// One procedure parameter.
#[derive(Debug, Clone)]
pub struct Param {
    pub name: String,
    /// `BYVAL`: the procedure gets a copy, and the caller's variable is
    /// never written. Without it a variable argument is passed by
    /// reference, as in QuickBASIC.
    pub byval: bool,
    /// Written `name()`: an array, passed by reference.
    pub array: bool,
    /// Declared type from an `AS` clause; `None` means the type comes from the
    /// name's suffix, as it always has.
    pub ty: Option<TypeRef>,
}

/// One field of a user-defined TYPE.
#[derive(Debug, Clone)]
pub struct FieldDecl {
    pub name: String,
    pub ty: TypeRef,
}

/// A target that can be assigned to: a variable, or one array element.
///
/// Introduced so that statements which read into a variable -- INPUT, LINE
/// INPUT, INPUT #, READ, and now SWAP -- can also target an array element.
/// They previously held a bare `String`, so `INPUT A(3)` and `READ A(I)` were
/// impossible to express.
#[derive(Debug, Clone)]
pub struct LValue {
    pub name: String,
    /// Subscripts, when the target is an array element.
    pub indices: Option<Vec<Expr>>,
    /// Record field path, e.g. `p.origin.x` gives ["ORIGIN", "X"].
    pub fields: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct ArrayDecl {
    pub name: String,
    pub dimensions: Vec<Expr>,
    /// Lower bounds, as in [`Declarator::lowers`].
    pub lowers: Vec<Option<Expr>>,
}

/// Where a `RESUME` goes back to.
#[derive(Debug, Clone)]
pub enum ResumeTarget {
    /// Bare `RESUME`, and `RESUME 0`: retry the statement that failed.
    Same,
    /// `RESUME NEXT`: carry on at the statement after it.
    Next,
    /// `RESUME n`: carry on somewhere else entirely.
    At(GotoTarget),
}

#[derive(Debug, Clone)]
pub enum GotoTarget {
    Line(u32),
    Label(String),
}

#[derive(Debug, Clone)]
pub enum Expr {
    Literal(Literal),
    Variable(String),
    ArrayAccess {
        name: String,
        indices: Vec<Expr>,
    },
    Unary {
        op: UnaryOp,
        operand: Box<Expr>,
    },
    Binary {
        op: BinaryOp,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    FnCall {
        name: String,
        args: Vec<Expr>,
    },
    /// Record field access: `v.field`
    Field {
        base: Box<Expr>,
        field: String,
    },
    /// A variable, element, field or call in parentheses: `(A)`. The value
    /// is the operand's, but it is an expression rather than a variable, so
    /// a by-reference parameter is given a copy of it, as in QuickBASIC.
    /// Sema removes every one not passed to a by-reference parameter, where
    /// it is only grouping; parentheses around anything else leave none.
    Paren(Box<Expr>),
}

#[derive(Debug, Clone)]
pub enum Literal {
    /// A whole number, typed by its size: INTEGER if it fits 16 bits, else
    /// LONG. The lexer makes anything wider than LONG a `Float`.
    Integer(i64),
    /// A whole number that is a LONG whatever its size (`5&`, `&HFFFF&`).
    Long(i64),
    /// A SINGLE (`1.5!`), its value already rounded to one.
    Single(f64),
    /// A DOUBLE.
    Float(f64),
    String(String),
}

impl Literal {
    /// The type a numeric literal has, or None for a string.
    pub fn numeric_type(&self) -> Option<DataType> {
        match self {
            Literal::Integer(n) if i16::try_from(*n).is_ok() => Some(DataType::Integer),
            Literal::Integer(_) | Literal::Long(_) => Some(DataType::Long),
            Literal::Single(_) => Some(DataType::Single),
            Literal::Float(_) => Some(DataType::Double),
            Literal::String(_) => None,
        }
    }

    /// The value of a numeric literal as a double.
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Literal::Integer(n) | Literal::Long(n) => Some(*n as f64),
            Literal::Single(f) | Literal::Float(f) => Some(*f),
            Literal::String(_) => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum UnaryOp {
    Neg,
    Not,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    IntDiv,
    Mod,
    Pow,
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,
    And,
    Or,
    Xor,
    /// Bitwise equivalence: `NOT (a XOR b)`.
    Eqv,
    /// Bitwise implication: `(NOT a) OR b`.
    Imp,
}

/// BASIC data types following GW-BASIC/QuickBASIC conventions
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataType {
    Integer, // % - 16-bit signed (i16)
    Long,    // & - 32-bit signed (i32)
    Single,  // ! - 32-bit float (f32)
    Double,  // # - 64-bit float (f64) - DEFAULT for unsuffixed
    String,  // $ - heap-allocated string
}

impl DataType {
    /// Determine type from variable name suffix
    pub fn from_suffix(name: &str) -> DataType {
        match name.chars().last() {
            Some('%') => DataType::Integer,
            Some('&') => DataType::Long,
            Some('!') => DataType::Single,
            Some('#') => DataType::Double,
            Some('$') => DataType::String,
            _ => DataType::Double, // DEFAULT for unsuffixed variables
        }
    }

    /// The storage class of a declared type.
    ///
    /// A record has no scalar class of its own; callers that can encounter one
    /// check for `TypeRef::Record` before asking.
    pub fn from_type_ref(ty: &TypeRef) -> DataType {
        match ty {
            TypeRef::Integer => DataType::Integer,
            TypeRef::Long => DataType::Long,
            TypeRef::Single => DataType::Single,
            TypeRef::Double => DataType::Double,
            TypeRef::FixedString(_) => DataType::String,
            TypeRef::Record(_) => DataType::Double,
        }
    }

    /// Check if this is an integer type (Integer or Long)
    pub fn is_integer(&self) -> bool {
        matches!(self, DataType::Integer | DataType::Long)
    }
}

/// Every nested statement body directly contained by `stmt`.
///
/// This is the single place that knows which `Stmt` variants carry child
/// statements. Any pass that walks the AST must go through it, so that adding a
/// block-bearing statement cannot silently leave a walker behind: omitting
/// `SelectCase` here previously caused `GOSUB` inside a `SELECT CASE` to fail to
/// link and `DATA` inside one to be dropped.
pub fn child_bodies(stmt: &Stmt) -> Vec<&[Stmt]> {
    match &stmt.kind {
        StmtKind::If {
            then_branch,
            else_branch,
            ..
        } => {
            let mut v = vec![then_branch.as_slice()];
            if let Some(eb) = else_branch {
                v.push(eb.as_slice());
            }
            v
        }
        StmtKind::SelectCase { cases, .. } => {
            cases.iter().map(|(_, body)| body.as_slice()).collect()
        }
        StmtKind::For { body, .. }
        | StmtKind::While { body, .. }
        | StmtKind::DoLoop { body, .. }
        | StmtKind::Sub { body, .. }
        | StmtKind::Function { body, .. } => vec![body.as_slice()],
        _ => vec![],
    }
}

// Parse errors and block terminators

/// A block-closing keyword, consumed by `parse_statement` on behalf of the
/// enclosing block parser.
///
/// BASIC's block terminators are statements syntactically, but they belong to
/// the construct that opened the block, so `parse_statement` hands the matching
/// one back to the enclosing parser (`parse_if_body`, `parse_for`, ...) as a
/// normal end-of-body. Any terminator that reaches the top level without a
/// matching opener becomes a diagnostic there.
///
/// This used to travel through the error channel as `ParseError::Block`, which
/// worked but meant `?` could not be trusted: every `?` in the parser might be
/// propagating an ordinary end-of-block rather than a failure, and a stray
/// terminator would be caught by whichever enclosing block parser matched it
/// first. It is now part of [`Parsed`], so `?` carries only real errors.
///
/// Conditions travel as payloads rather than through parser fields, so a
/// terminator cannot be separated from its expression.
#[derive(Debug, Clone)]
pub enum BlockEnd {
    EndIf,
    EndSub,
    EndFunction,
    EndSelect,
    /// `NEXT [var [, var]...]`. The names are carried rather than discarded so
    /// that `FOR I ... NEXT J` can be refused and `NEXT J, I` can close both
    /// loops. Empty means a bare `NEXT`, which closes the innermost loop.
    Next(Vec<String>),
    Wend,
    Loop,
    LoopWhile(Expr),
    LoopUntil(Expr),
    Else,
    ElseIf(Expr),
}

impl BlockEnd {
    /// The source keyword, for diagnostics about an unmatched terminator.
    pub(super) fn keyword(&self) -> &'static str {
        match self {
            BlockEnd::EndIf => "END IF",
            BlockEnd::EndSub => "END SUB",
            BlockEnd::EndFunction => "END FUNCTION",
            BlockEnd::EndSelect => "END SELECT",
            BlockEnd::Next(_) => "NEXT",
            BlockEnd::Wend => "WEND",
            BlockEnd::Loop | BlockEnd::LoopWhile(_) | BlockEnd::LoopUntil(_) => "LOOP",
            BlockEnd::Else => "ELSE",
            BlockEnd::ElseIf(_) => "ELSEIF",
        }
    }

    /// The construct this terminator closes, for the "without matching X" hint.
    pub(super) fn opener(&self) -> &'static str {
        match self {
            BlockEnd::EndIf | BlockEnd::Else | BlockEnd::ElseIf(_) => "IF",
            BlockEnd::EndSub => "SUB",
            BlockEnd::EndFunction => "FUNCTION",
            BlockEnd::EndSelect => "SELECT CASE",
            BlockEnd::Next(_) => "FOR",
            BlockEnd::Wend => "WHILE",
            BlockEnd::Loop | BlockEnd::LoopWhile(_) | BlockEnd::LoopUntil(_) => "DO",
        }
    }
}

/// The result of parsing one statement: the statement, or the terminator that
/// closed the block it was in.
///
/// Generic over the item so that `parse_statement_kind` (which yields a
/// `StmtKind`) and `parse_statement` (which tags it with a line to make a
/// `Stmt`) can share one type.
#[derive(Debug, Clone)]
pub enum Parsed<T> {
    Item(T),
    End(BlockEnd),
}

/// Why parsing of a statement stopped.
#[derive(Debug, Clone)]
pub enum ParseError {
    /// A syntax error at the parser's current position.
    Error(String),
    /// A syntax error belonging to an earlier line -- the opener of a block
    /// that was never closed. Without this the diagnostic lands on end of file,
    /// which is where the parser noticed rather than where the mistake is.
    ErrorAt(u32, String),
    /// A statement refused for a reason the parser can state, with that
    /// reason as a follow-up note -- the shape sema's diagnostics take, so a
    /// refusal reads the same whichever pass makes it.
    Refused(String, String),
}

impl ParseError {
    /// The line this error belongs to, if it names one of its own.
    pub(super) fn line(&self) -> Option<u32> {
        match self {
            ParseError::Error(_) | ParseError::Refused(..) => None,
            ParseError::ErrorAt(line, _) => Some(*line),
        }
    }

    /// The follow-up line to print after the error, when there is one.
    pub fn note(&self) -> Option<&str> {
        match self {
            ParseError::Refused(_, note) => Some(note),
            ParseError::Error(_) | ParseError::ErrorAt(..) => None,
        }
    }
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ParseError::Error(msg) | ParseError::ErrorAt(_, msg) | ParseError::Refused(msg, _) => {
                write!(f, "{}", msg)
            }
        }
    }
}

/// A parse error together with the source line it was found on.
#[derive(Debug, Clone)]
pub struct LocatedParseError {
    /// Source line, or 0 when the line is unknown.
    pub line: u32,
    pub error: ParseError,
}

impl std::fmt::Display for LocatedParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.error)
    }
}

/// How a token is written in BASIC source, for diagnostics.
///
/// Every fixed token has a spelling, so a diagnostic can quote what the
/// programmer would have typed. Errors used to fall back to `{:?}` and show
/// Rust variant names instead -- "Expected To, got Integer(2)" rather than
/// "expected TO, got 2", and `EndSelect`, `LParen` and `Ne` at people who had
/// written `END SELECT`, `(` and `<>`.
pub(super) fn token_spelling(tok: &Token) -> Option<&'static str> {
    Some(match tok {
        Token::Print => "PRINT",
        Token::Input => "INPUT",
        Token::Line => "LINE",
        Token::Let => "LET",
        Token::Dim => "DIM",
        Token::If => "IF",
        Token::Then => "THEN",
        Token::Else => "ELSE",
        Token::ElseIf => "ELSEIF",
        Token::EndIf => "ENDIF",
        Token::For => "FOR",
        Token::To => "TO",
        Token::Step => "STEP",
        Token::Next => "NEXT",
        Token::While => "WHILE",
        Token::Wend => "WEND",
        Token::Do => "DO",
        Token::Loop => "LOOP",
        Token::Until => "UNTIL",
        Token::Goto => "GOTO",
        Token::Gosub => "GOSUB",
        Token::Return => "RETURN",
        Token::On => "ON",
        Token::Sub => "SUB",
        Token::EndSub => "ENDSUB",
        Token::Function => "FUNCTION",
        Token::EndFunction => "ENDFUNCTION",
        Token::Select => "SELECT",
        Token::Case => "CASE",
        Token::EndSelect => "ENDSELECT",
        Token::End => "END",
        Token::Stop => "STOP",
        Token::DataText(_) => "DATA",
        Token::Read => "READ",
        Token::DefType(w) => match w {
            DataTypeWord::Integer => "DEFINT",
            DataTypeWord::Long => "DEFLNG",
            DataTypeWord::Single => "DEFSNG",
            DataTypeWord::Double => "DEFDBL",
            DataTypeWord::String => "DEFSTR",
        },
        Token::Beep => "BEEP",
        Token::System => "SYSTEM",
        Token::Locate => "LOCATE",
        Token::Color => "COLOR",
        Token::Randomize => "RANDOMIZE",
        Token::Resume => "RESUME",
        Token::Restore => "RESTORE",
        Token::Cls => "CLS",
        Token::Open => "OPEN",
        Token::Close => "CLOSE",
        Token::As => "AS",
        Token::Output => "OUTPUT",
        Token::Append => "APPEND",
        Token::And => "AND",
        Token::Or => "OR",
        Token::Not => "NOT",
        Token::Xor => "XOR",
        Token::Eqv => "EQV",
        Token::Imp => "IMP",
        Token::Mod => "MOD",
        Token::Using => "USING",
        Token::Swap => "SWAP",
        Token::Const => "CONST",
        Token::Write => "WRITE",
        Token::Exit => "EXIT",
        Token::Def => "DEF",
        Token::Option => "OPTION",
        Token::Base => "BASE",
        Token::Redim => "REDIM",
        Token::Preserve => "PRESERVE",
        Token::Type => "TYPE",
        Token::EndType => "ENDTYPE",
        Token::Plus => "+",
        Token::Minus => "-",
        Token::Star => "*",
        Token::Slash => "/",
        Token::Backslash => "\\",
        Token::Caret => "^",
        Token::Eq => "=",
        Token::Ne => "<>",
        Token::Lt => "<",
        Token::Gt => ">",
        Token::Le => "<=",
        Token::Ge => ">=",
        Token::LParen => "(",
        Token::RParen => ")",
        Token::Comma => ",",
        Token::Semicolon => ";",
        Token::Colon => ":",
        Token::Hash => "#",
        Token::Dot => ".",
        _ => return None,
    })
}

/// Human-readable name for a token, for diagnostics.
pub(super) fn describe_token(tok: &Token) -> String {
    match tok {
        Token::Ident(n) => format!("identifier '{}'", n),
        Token::Integer(n) => format!("{}", n),
        Token::Float(f) => format!("{}", f),
        Token::String(s) => format!("string \"{}\"", s),
        Token::Newline | Token::Rem => "end of line".to_string(),
        Token::Eof => "end of file".to_string(),
        Token::LineNumber(n) => format!("line number {}", n),
        other => token_spelling(other)
            .map(str::to_string)
            .unwrap_or_else(|| format!("{:?}", other)),
    }
}

/// One item of a `DATA` statement, as written.
///
/// Kept as text: GW-BASIC decides what an item is when it is READ, so `007`
/// reads as the string "007" or the number 7, and `"12"` as a string only.
/// Classifying here, as this used to, turned `DATA 007` into 7 before any
/// READ asked, so READ A$ gave " 7".
#[derive(Debug, Clone, PartialEq)]
pub struct DataItem {
    pub text: String,
    /// Whether it was written in quotes, which decides both whether the
    /// surrounding spaces were significant and whether it can be a number.
    pub quoted: bool,
}

/// Split a `DATA` operand into its items.
///
/// Items are separated by commas outside quotes. An unquoted item has its
/// surrounding spaces trimmed; a quoted one keeps everything between the quotes,
/// which is why quotes are needed for an item containing a comma, a colon, or
/// spaces that matter. A doubled `""` inside quotes is one quote character, as
/// everywhere else in the language.
pub(super) fn split_data_items(text: &str) -> Vec<DataItem> {
    // `DATA` with nothing after it declares no items at all, as against
    // `DATA ,` which declares two empty ones.
    if text.trim().is_empty() {
        return Vec::new();
    }

    let mut items = Vec::new();
    let mut chars = text.chars().peekable();
    loop {
        while chars.peek() == Some(&' ') || chars.peek() == Some(&'\t') {
            chars.next();
        }

        let item = if chars.peek() == Some(&'"') {
            chars.next();
            let mut body = String::new();
            while let Some(c) = chars.next() {
                if c == '"' {
                    // A doubled quote is one quote character, as everywhere
                    // else in the language.
                    if chars.peek() == Some(&'"') {
                        chars.next();
                        body.push('"');
                        continue;
                    }
                    break;
                }
                body.push(c);
            }
            // Whatever separates the closing quote from the comma is not data.
            while chars.peek().is_some_and(|c| *c != ',') {
                chars.next();
            }
            DataItem {
                text: body,
                quoted: true,
            }
        } else {
            let mut body = String::new();
            while chars.peek().is_some_and(|c| *c != ',') {
                body.push(chars.next().unwrap());
            }
            DataItem {
                text: body.trim().to_string(),
                quoted: false,
            }
        };
        items.push(item);

        match chars.next() {
            Some(',') => continue,
            _ => break,
        }
    }
    items
}

/// Shorthand for the parser's result type.
pub(super) type PResult<T> = Result<T, ParseError>;

/// Convert an expression representing a variable, array element, or record
/// field path into an `LValue` (used by `MID$(target, ...)` and `GET`/`PUT`).
pub(super) fn expr_to_lvalue(expr: Expr) -> Option<LValue> {
    let mut fields = Vec::new();
    let mut cur = expr;
    loop {
        match cur {
            Expr::Field { base, field } => {
                fields.push(field);
                cur = *base;
            }
            Expr::Variable(name) => {
                fields.reverse();
                return Some(LValue {
                    name,
                    indices: None,
                    fields,
                });
            }
            Expr::ArrayAccess { name, indices }
            | Expr::FnCall {
                name,
                args: indices,
            } => {
                fields.reverse();
                return Some(LValue {
                    name,
                    indices: Some(indices),
                    fields,
                });
            }
            _ => return None,
        }
    }
}

/// Build a syntax error.
pub(super) fn err<T>(msg: impl Into<String>) -> PResult<T> {
    Err(ParseError::Error(msg.into()))
}
