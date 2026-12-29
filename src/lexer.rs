//! BASIC lexer - tokenizes source into tokens

// Copyright (c) 2025-2026 Jeff Garzik
// SPDX-License-Identifier: MIT

use std::iter::Peekable;
use std::str::Chars;

/// An identifier, as the lexer already normalized it.
///
/// [`Lexer::read_identifier`] uppercases every character of every name, so by
/// the time one reaches the parser, sema or codegen it is *already* upper case.
/// Sixty-odd call sites used to write `name.to_uppercase()` to say so, each
/// allocating a fresh `String` to produce the string it was handed.
///
/// This states the invariant in one place and checks it, rather than having
/// every consumer defensively re-establish it -- and re-establish it slightly
/// differently, which is how `Symbols::lookup_array` came to uppercase the name
/// for its module-level lookup but not for its procedure-local one.
///
/// The check is `debug_assert`, so it costs nothing in the shipped compiler and
/// fires during `cargo test` in a debug profile if a name ever arrives raw.
pub fn normalized(name: &str) -> &str {
    debug_assert!(
        !name.chars().any(char::is_lowercase),
        "identifier '{}' was not uppercased by the lexer",
        name
    );
    name
}

/// Recognise a keyword.
///
/// A `match` on the string rather than a `HashMap`: rustc lowers this to a
/// switch on length followed by a memcmp chain, so there is no lazy-init check,
/// no hashing and no clone of the matched token on every identifier scanned.
///
/// REM and DATA are absent deliberately -- `next_token` intercepts both before
/// this is reached. REM introduces a comment; DATA's operand is raw text rather
/// than a token sequence, so it arrives as a single `Token::DataText`.
fn keyword(s: &str) -> Option<Token> {
    match s {
        "PRINT" => Some(Token::Print),
        "INPUT" => Some(Token::Input),
        "LINE" => Some(Token::Line),
        "LET" => Some(Token::Let),
        "DIM" => Some(Token::Dim),
        "IF" => Some(Token::If),
        "THEN" => Some(Token::Then),
        "ELSE" => Some(Token::Else),
        "ELSEIF" => Some(Token::ElseIf),
        "ENDIF" => Some(Token::EndIf),
        "FOR" => Some(Token::For),
        "TO" => Some(Token::To),
        "STEP" => Some(Token::Step),
        "NEXT" => Some(Token::Next),
        "WHILE" => Some(Token::While),
        "WEND" => Some(Token::Wend),
        "DO" => Some(Token::Do),
        "LOOP" => Some(Token::Loop),
        "UNTIL" => Some(Token::Until),
        "GOTO" => Some(Token::Goto),
        "GOSUB" => Some(Token::Gosub),
        "RETURN" => Some(Token::Return),
        "ON" => Some(Token::On),
        "SUB" => Some(Token::Sub),
        "ENDSUB" => Some(Token::EndSub),
        "FUNCTION" => Some(Token::Function),
        "ENDFUNCTION" => Some(Token::EndFunction),
        "SELECT" => Some(Token::Select),
        "CASE" => Some(Token::Case),
        "ENDSELECT" => Some(Token::EndSelect),
        "END" => Some(Token::End),
        "STOP" => Some(Token::Stop),
        "READ" => Some(Token::Read),
        "DEFINT" => Some(Token::DefType(DataTypeWord::Integer)),
        "DEFLNG" => Some(Token::DefType(DataTypeWord::Long)),
        "DEFSNG" => Some(Token::DefType(DataTypeWord::Single)),
        "DEFDBL" => Some(Token::DefType(DataTypeWord::Double)),
        "DEFSTR" => Some(Token::DefType(DataTypeWord::String)),
        "BEEP" => Some(Token::Beep),
        "SYSTEM" => Some(Token::System),
        "LOCATE" => Some(Token::Locate),
        "COLOR" => Some(Token::Color),
        "RANDOMIZE" => Some(Token::Randomize),
        "RESUME" => Some(Token::Resume),
        "RESTORE" => Some(Token::Restore),
        "CLS" => Some(Token::Cls),
        "OPEN" => Some(Token::Open),
        "CLOSE" => Some(Token::Close),
        "AS" => Some(Token::As),
        "OUTPUT" => Some(Token::Output),
        "APPEND" => Some(Token::Append),
        "AND" => Some(Token::And),
        "OR" => Some(Token::Or),
        "NOT" => Some(Token::Not),
        "XOR" => Some(Token::Xor),
        "EQV" => Some(Token::Eqv),
        "IMP" => Some(Token::Imp),
        "MOD" => Some(Token::Mod),
        "USING" => Some(Token::Using),
        "SWAP" => Some(Token::Swap),
        "CONST" => Some(Token::Const),
        "WRITE" => Some(Token::Write),
        "EXIT" => Some(Token::Exit),
        "DEF" => Some(Token::Def),
        "OPTION" => Some(Token::Option),
        "BASE" => Some(Token::Base),
        "REDIM" => Some(Token::Redim),
        "PRESERVE" => Some(Token::Preserve),
        "TYPE" => Some(Token::Type),
        "ENDTYPE" => Some(Token::EndType),
        _ => None,
    }
}

/// The type a `DEF*` statement names.
///
/// Spelled out here rather than reusing the parser's `DataType` so the lexer
/// keeps no dependency on the parser.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataTypeWord {
    Integer,
    Long,
    Single,
    Double,
    String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Token {
    // Literals
    /// A whole number: an INTEGER if it fits 16 bits, otherwise a LONG.
    Integer(i64),
    /// A whole number written as a LONG (`5&`, `&HFFFF&`), whatever its size.
    Long(i64),
    /// A number written as a SINGLE (`1.5!`), already rounded to one.
    Single(f64),
    /// A DOUBLE: any number with a point or exponent, or written with `#`.
    Float(f64),
    String(String),

    // Identifier with optional type suffix
    Ident(String),

    // Keywords
    Print,
    Input,
    Line,
    Let,
    Dim,
    If,
    Then,
    Else,
    ElseIf,
    EndIf,
    For,
    To,
    Step,
    Next,
    While,
    Wend,
    Do,
    Loop,
    Until,
    Goto,
    Gosub,
    Return,
    On,
    Sub,
    EndSub,
    Function,
    EndFunction,
    Select,
    Case,
    EndSelect,
    End,
    Stop,
    /// `REM ...` comment running to end of line. Kept distinct from
    /// `Newline` so `IF C THEN REM ...` parses as a single-line IF rather
    /// than opening a block IF, while `IF C THEN ' ...` stays a block IF.
    Rem,
    /// `DATA` together with its operand, captured as raw source text.
    /// See `Lexer::read_data_text` for why it is not tokenized.
    DataText(String),
    Read,
    /// `DEFINT`/`DEFLNG`/`DEFSNG`/`DEFDBL`/`DEFSTR`, carrying which one.
    DefType(DataTypeWord),
    Beep,
    System,
    Locate,
    Color,
    Randomize,
    Resume,
    Restore,
    Cls,
    Open,
    Close,
    As,
    Output,
    Append,
    And,
    Or,
    Not,
    Xor,
    Eqv,
    Imp,
    Mod,
    Using,
    Swap,
    Const,
    Write,
    Exit,
    Def,
    Option,
    Base,
    Redim,
    Preserve,
    Type,
    EndType,

    // Operators
    Plus,
    Minus,
    Star,
    Slash,
    Backslash,
    Caret,
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,

    // Punctuation
    LParen,
    RParen,
    Comma,
    Semicolon,
    Colon,
    Hash,
    Dot,

    // Special
    Newline,
    LineNumber(u32),
    Eof,
}

/// Keywords that take a `#n` file channel immediately after them (`PRINT#1`,
/// `INPUT#1`, `CLOSE#1`, `AS#1`, ...), so `#` must stay `Token::Hash` rather
/// than turning the keyword into a DOUBLE-typed identifier.
fn is_file_hash_keyword(s: &str) -> bool {
    matches!(
        s,
        "PRINT"
            | "INPUT"
            | "WRITE"
            | "CLOSE"
            | "GET"
            | "PUT"
            | "FIELD"
            | "LOCK"
            | "UNLOCK"
            | "SEEK"
            | "WIDTH"
            | "AS"
    )
}

pub struct Lexer<'a> {
    chars: Peekable<Chars<'a>>,
    line: u32,
    at_line_start: bool,
    /// True when the immediately preceding token was a numeric literal with no
    /// intervening whitespace, enabling vintage packed keywords (`1TOQ1`,
    /// `1ANDC1`, `0STEP-1`, `1ELSE`) without affecting normal identifiers.
    after_number: bool,
    /// Source line of each token produced by `tokenize`, parallel to its output.
    lines: Vec<u32>,
}

impl<'a> Lexer<'a> {
    pub fn new(input: &'a str) -> Self {
        Lexer {
            chars: input.chars().peekable(),
            line: 1,
            at_line_start: true,
            after_number: false,
            lines: Vec::new(),
        }
    }

    fn advance(&mut self) -> Option<char> {
        self.chars.next()
    }

    fn peek(&mut self) -> Option<char> {
        self.chars.peek().copied()
    }

    /// The character `n` places ahead, without consuming anything.
    fn peek_at(&self, n: usize) -> Option<char> {
        self.chars.clone().nth(n)
    }

    fn skip_whitespace(&mut self) {
        while let Some(c) = self.peek() {
            if c == ' ' || c == '\t' || c == '\r' {
                self.advance();
                self.after_number = false;
            } else {
                break;
            }
        }
    }

    fn skip_comment(&mut self) {
        // Skip until newline or DOS Ctrl-Z EOF.
        while let Some(c) = self.peek() {
            if c == '\n' || c == '\x1a' {
                break;
            }
            self.advance();
        }
    }

    /// Scan a string literal. The opening quote is already consumed.
    ///
    /// GW-BASIC's rules: the first quote ends it, so `"a""b"` is two strings
    /// side by side (PRINT shows `ab`) -- there is no escape, and a quote is
    /// written `CHR$(34)`. A string the line ends inside closes there, which
    /// is how `PRINT "Hello` is written in many a listing. The newline is
    /// left for `next_token`, which owns `at_line_start`.
    fn read_string(&mut self) -> String {
        let mut s = String::new();
        while let Some(c) = self.peek() {
            match c {
                '"' => {
                    self.advance();
                    break;
                }
                '\r' | '\n' | '\x1a' => break,
                _ => s.push(self.advance().unwrap()),
            }
        }
        s
    }

    /// Scan the operand of a `DATA` statement as raw source text.
    ///
    /// DATA items are not expressions and cannot be reassembled from tokens:
    /// [`Self::read_identifier`] uppercases, so `DATA hello` would come back as
    /// `HELLO`, and `DATA 007` and `DATA 1.50` would lose their spelling. So the
    /// text is taken verbatim and split by the parser, which is also how the
    /// interpreters this follows did it.
    ///
    /// Scanning stops at end of line, or at a colon *outside* quotes so that a
    /// statement may follow on the same line -- which is what this compiler has
    /// always allowed. GW-BASIC runs DATA to the end of the line and treats a
    /// colon as data; nothing in the wild depends on that, and stopping keeps
    /// `DATA 1,2 : PRINT 3` working.
    ///
    /// The newline itself is left for `next_token`, which owns `at_line_start`.
    fn read_data_text(&mut self) -> String {
        let mut s = String::new();
        let mut in_quotes = false;
        while let Some(c) = self.peek() {
            match c {
                '\n' | '\x1a' => break,
                ':' if !in_quotes => break,
                '"' => in_quotes = !in_quotes,
                _ => {}
            }
            s.push(self.advance().unwrap());
        }
        s
    }

    /// Scan a decimal number.
    ///
    /// An integer too large for LONG becomes a Double rather than silently
    /// wrapping, which is what MS BASIC does; a malformed number is an error
    /// rather than a silent 0.
    fn read_number(&mut self, first: char) -> Result<Token, String> {
        let mut s = String::new();
        s.push(first);

        // A leading '.' means the decimal point is already consumed.
        let mut is_float = first == '.';
        let mut has_exponent = false;

        while let Some(c) = self.peek() {
            if c.is_ascii_digit() {
                s.push(self.advance().unwrap());
            } else if c == '.' && !is_float && !has_exponent {
                is_float = true;
                s.push(self.advance().unwrap());
            } else if (c == 'e' || c == 'E' || c == 'd' || c == 'D')
                && !has_exponent
                && self.is_exponent_start()
            {
                has_exponent = true;
                is_float = true;
                s.push(self.advance().unwrap());
                // Handle optional sign after exponent
                if let Some(sign) = self.peek()
                    && (sign == '+' || sign == '-')
                {
                    s.push(self.advance().unwrap());
                }
            } else {
                break;
            }
        }

        // Replace D with E for parsing
        let s = s.replace(['d', 'D'], "e");

        // A type suffix, as GW-BASIC allows: `5%`, `5&`, `1.5!`, `1.5#`. `&`
        // before H, O, B or a digit starts a radix literal instead, which no
        // number is followed by.
        let suffix = match (self.peek(), self.peek_at(1)) {
            (Some(c @ ('%' | '!' | '#')), _) => Some(c),
            (Some('&'), next) if !next.is_some_and(|n| n.is_ascii_alphanumeric()) => Some('&'),
            _ => None,
        };
        if suffix.is_some() {
            self.advance();
        }

        // `parse::<f64>()` answers `inf` for a literal too large to represent
        // rather than failing, so an overflow used to slip through as a silent
        // infinity -- the one numeric form in this lexer that guessed.
        let finite = |v: f64, text: &str| {
            if v.is_finite() {
                Ok(Token::Float(v))
            } else {
                Err(format!("number '{}' is too large", text))
            }
        };

        match suffix {
            Some(c @ ('%' | '&')) => {
                // The lexer sees no sign, so only the top of the range can be
                // exceeded here; -32768% is -(32768%), which is refused, as it
                // is in GW-BASIC.
                let (name, hi) = if c == '%' {
                    ("INTEGER", i64::from(i16::MAX))
                } else {
                    ("LONG", i64::from(i32::MAX))
                };
                if is_float {
                    return Err(format!(
                        "'{}{}' is an {} and cannot have a fraction or exponent",
                        s, c, name
                    ));
                }
                match s.parse::<i64>() {
                    Ok(n) if n <= hi => Ok(if c == '%' {
                        Token::Integer(n)
                    } else {
                        Token::Long(n)
                    }),
                    _ => Err(format!("'{}{}' does not fit an {}", s, c, name)),
                }
            }
            Some('!') => match s.parse::<f64>() {
                Ok(v) if (v as f32).is_finite() => Ok(Token::Single(f64::from(v as f32))),
                Ok(_) => Err(format!("'{}!' does not fit a SINGLE", s)),
                Err(_) => Err(format!("malformed number '{}'", s)),
            },
            Some(_) => match s.parse::<f64>() {
                Ok(v) => finite(v, &s),
                Err(_) => Err(format!("malformed number '{}'", s)),
            },
            None if is_float => match s.parse::<f64>() {
                Ok(v) => finite(v, &s),
                Err(_) => Err(format!("malformed number '{}'", s)),
            },
            None => match s.parse::<i32>() {
                Ok(n) => Ok(Token::Integer(n as i64)),
                // Outside LONG range: widen to Double, as MS BASIC does, rather
                // than truncating to 32 bits.
                Err(_) => match s.parse::<f64>() {
                    Ok(v) => finite(v, &s),
                    Err(_) => Err(format!("number '{}' is too large", s)),
                },
            },
        }
    }

    /// Scan the digits of a radix literal (`&H`, `&O`, `&B`, or bare `&`).
    ///
    /// QuickBASIC's widths: a value that fits 16 bits is an INTEGER, read as
    /// two's complement, so `&HFFFF` is -1 and `&H8000` is -32768; one that
    /// fits 32 bits is a LONG, likewise, so `&HFFFFFFFF` is -1. A trailing `&`
    /// makes it a LONG whatever its size (`&HFFFF&` is 65535), and `%` insists
    /// on an INTEGER. An empty digit run or an out-of-range value is an error;
    /// both used to yield 0, and the suffix used to be ignored.
    fn read_radix(&mut self, radix: u32, sigil: &str) -> Result<Token, String> {
        let mut s = String::new();
        while let Some(c) = self.peek() {
            if c.is_digit(radix) {
                s.push(self.advance().unwrap());
            } else {
                break;
            }
        }
        if s.is_empty() {
            return Err(format!(
                "'{}' must be followed by at least one digit",
                sigil
            ));
        }
        let suffix = match self.peek() {
            Some(c @ ('%' | '&')) => {
                self.advance();
                Some(c)
            }
            _ => None,
        };
        let v = match u32::from_str_radix(&s, radix) {
            Ok(v) => v,
            Err(_) => return Err(format!("{}{} does not fit in 32 bits", sigil, s)),
        };
        match suffix {
            Some('&') => Ok(Token::Long(i64::from(v as i32))),
            Some(_) if v > 0xFFFF => Err(format!("{}{}% does not fit an INTEGER", sigil, s)),
            _ if v <= 0xFFFF => Ok(Token::Integer(i64::from(v as u16 as i16))),
            _ => Ok(Token::Long(i64::from(v as i32))),
        }
    }

    /// Scan an identifier, uppercasing it.
    ///
    /// This is where BASIC's case-insensitivity is implemented, and it is the
    /// only place: every name that reaches the AST has been through here, and
    /// the entry gate in `next_token` is `is_ascii_alphabetic`, so there is no
    /// Unicode folding to worry about and the type suffixes (`% & ! # $`) are
    /// case-invariant. See [`normalized`] for the invariant this establishes.
    fn read_identifier(&mut self, first: char) -> String {
        let mut s = String::new();
        s.push(first.to_ascii_uppercase());

        // A dot belongs to the name, as in GW-BASIC (`MY.VAR`), when a letter
        // or digit follows it. The parser splits it again where the part
        // before the dot is a record variable (`P.X`).
        while let Some(c) = self.peek() {
            let dotted = c == '.' && self.peek_at(1).is_some_and(|n| n.is_ascii_alphanumeric());
            if c.is_ascii_alphanumeric() || c == '_' || dotted {
                s.push(self.advance().unwrap().to_ascii_uppercase());
            } else {
                break;
            }
        }

        // Check for type suffix. File-channel keywords (`PRINT#1`, `CLOSE#1`,
        // `INPUT#1`, `AS#1`, ...) leave `#` as `Token::Hash` rather than
        // turning the keyword into a DOUBLE-typed identifier.
        if let Some(c) = self.peek()
            && (c == '%'
                || c == '&'
                || c == '!'
                || c == '$'
                || (c == '#' && !is_file_hash_keyword(&s)))
        {
            s.push(self.advance().unwrap());
        }

        s
    }

    /// True if the `E`/`D` currently at `peek()` is followed by exponent
    /// digits (`[+-]?[0-9]`), so `1ELSE` or `1EQV` stays `1` + keyword.
    fn is_exponent_start(&self) -> bool {
        match self.peek_at(1) {
            Some(d) if d.is_ascii_digit() => true,
            Some('+' | '-') => self.peek_at(2).is_some_and(|d| d.is_ascii_digit()),
            _ => false,
        }
    }

    /// When an alphabetic character immediately follows a numeric literal with
    /// no whitespace (`1TOQ1`, `1ANDC1`, `0STEP-1`, `1ELSE`), peel off a
    /// leading expression-following keyword if present.
    fn try_packed_keyword(&mut self, first: char) -> Option<Token> {
        const PACKED: &[&str] = &[
            "STEP", "THEN", "ELSE", "AND", "XOR", "EQV", "IMP", "MOD", "TO", "OR",
        ];
        let f = first.to_ascii_uppercase();
        for &kw in PACKED {
            let bytes = kw.as_bytes();
            if bytes[0] as char != f {
                continue;
            }
            if bytes[1..].iter().enumerate().all(|(i, &b)| {
                self.peek_at(i)
                    .is_some_and(|c| c.to_ascii_uppercase() == b as char)
            }) {
                for _ in 1..bytes.len() {
                    self.advance();
                }
                return keyword(kw);
            }
        }
        None
    }

    /// Classify a scanned word as a keyword or an identifier.
    ///
    /// A word carrying a type suffix is always an identifier: keywords have no
    /// type, so `Line$` is a string variable, not the LINE keyword. Stripping
    /// the suffix before the lookup -- as this used to -- made every variable
    /// whose name matched a keyword unusable, which is why LANGREF's own
    /// `LINE INPUT #1, Line$` example did not compile.
    fn keyword_or_ident(&self, s: &str) -> Token {
        if s.ends_with(['%', '&', '!', '#', '$']) {
            return Token::Ident(s.to_string());
        }
        keyword(s).unwrap_or_else(|| Token::Ident(s.to_string()))
    }

    pub fn next_token(&mut self) -> Result<Token, String> {
        self.skip_whitespace();

        // A trailing `_` joins this line to the next one. The newline is
        // swallowed so no Newline token is produced and the statement carries
        // on, but the line counter still advances so diagnostics keep pointing
        // at the line the text was written on.
        while self.peek() == Some('_') {
            self.advance();
            self.skip_whitespace();
            if self.peek() != Some('\n') {
                return Err("'_' continues a line, so nothing may follow it".to_string());
            }
            self.advance();
            self.line += 1;
            self.skip_whitespace();
        }

        // Check for line number at start of line
        if self.at_line_start
            && let Some(c) = self.peek()
            && c.is_ascii_digit()
        {
            let mut num = String::new();
            while let Some(c) = self.peek() {
                if c.is_ascii_digit() {
                    num.push(self.advance().unwrap());
                } else {
                    break;
                }
            }
            self.at_line_start = false;
            self.skip_whitespace();
            // A number too large to represent used to become label 0,
            // so the program silently defined a label nobody wrote and
            // every GOTO to it failed separately -- past LONG range the
            // same digits lex as a Double. Every other numeric form in
            // this lexer refuses to guess; so does this one.
            return match num.parse::<u32>() {
                Ok(n) => Ok(Token::LineNumber(n)),
                Err(_) => Err(format!("line number '{}' is too large", num)),
            };
        }
        self.at_line_start = false;
        let was_after_number = self.after_number;
        self.after_number = false;

        let c = match self.advance() {
            Some('\x1a') | None => return Ok(Token::Eof),
            Some(c) => c,
        };

        match c {
            '\n' => {
                self.line += 1;
                self.at_line_start = true;
                Ok(Token::Newline)
            }

            '"' => Ok(Token::String(self.read_string())),

            // GW-BASIC's shorthand for PRINT.
            '?' => Ok(Token::Print),

            '\'' => {
                self.skip_comment();
                Ok(Token::Newline) // Treat comment as end of statement
            }

            '+' => Ok(Token::Plus),
            '-' => Ok(Token::Minus),
            '*' => Ok(Token::Star),
            '/' => Ok(Token::Slash),
            '\\' => Ok(Token::Backslash),
            '^' => Ok(Token::Caret),
            '(' => Ok(Token::LParen),
            ')' => Ok(Token::RParen),
            ',' => Ok(Token::Comma),
            // A '.' introduces a number when a digit follows (`.5`), and
            // otherwise separates a record variable from a field. Numbers that
            // start with a digit consume their own '.' in read_number.
            '.' => {
                if self.peek().is_some_and(|c| c.is_ascii_digit()) {
                    let tok = self.read_number('.')?;
                    self.after_number = true;
                    Ok(tok)
                } else {
                    Ok(Token::Dot)
                }
            }
            ';' => Ok(Token::Semicolon),
            ':' => Ok(Token::Colon),
            '#' => Ok(Token::Hash),

            // GW-BASIC accepts either order: `=>`, `=<` and `><` are `>=`,
            // `<=` and `<>`.
            '=' => match self.peek() {
                Some('>') => {
                    self.advance();
                    Ok(Token::Ge)
                }
                Some('<') => {
                    self.advance();
                    Ok(Token::Le)
                }
                _ => Ok(Token::Eq),
            },
            '<' => {
                if self.peek() == Some('>') {
                    self.advance();
                    Ok(Token::Ne)
                } else if self.peek() == Some('=') {
                    self.advance();
                    Ok(Token::Le)
                } else {
                    Ok(Token::Lt)
                }
            }
            '>' => {
                if self.peek() == Some('=') {
                    self.advance();
                    Ok(Token::Ge)
                } else if self.peek() == Some('<') {
                    self.advance();
                    Ok(Token::Ne)
                } else {
                    Ok(Token::Gt)
                }
            }

            // Radix literals. GW-BASIC spells these &H (hex), &O (octal) and
            // &B (binary); a bare & followed by digits is octal. Previously
            // only &H was recognized, so &O17 lexed as Ident("&") plus
            // Ident("O17") and silently produced garbage.
            '&' => {
                let tok = match self.peek() {
                    Some('H') | Some('h') => {
                        self.advance();
                        self.read_radix(16, "&H")?
                    }
                    Some('O') | Some('o') => {
                        self.advance();
                        self.read_radix(8, "&O")?
                    }
                    Some('B') | Some('b') => {
                        self.advance();
                        self.read_radix(2, "&B")?
                    }
                    Some(d) if d.is_digit(8) => self.read_radix(8, "&")?,
                    _ => {
                        return Err("stray '&': expected &H, &O, &B or octal digits".to_string());
                    }
                };
                self.after_number = true;
                Ok(tok)
            }

            _ if c.is_ascii_digit() => {
                let tok = self.read_number(c)?;
                self.after_number = true;
                Ok(tok)
            }

            _ if c.is_ascii_alphabetic() => {
                if was_after_number && let Some(kw) = self.try_packed_keyword(c) {
                    return Ok(kw);
                }
                let ident = self.read_identifier(c);

                // Handle REM as a line-ending comment token (distinct from
                // Newline so `IF C THEN REM ...` is a single-line IF).
                if ident == "REM" {
                    self.skip_comment();
                    return Ok(Token::Rem);
                }

                // DATA's operand is raw text, not a sequence of tokens; see
                // `read_data_text`. The comparison is against the bare word, so
                // a suffixed `Data$` is still an ordinary variable.
                if ident == "DATA" {
                    return Ok(Token::DataText(self.read_data_text()));
                }

                Ok(self.keyword_or_ident(&ident))
            }

            _ => Err(format!("Unexpected character: {}", c)),
        }
    }

    pub fn tokenize(&mut self) -> Result<Vec<Token>, String> {
        let mut tokens = Vec::new();
        self.lines.clear();
        loop {
            // Capture the line *before* scanning: consuming a newline advances
            // the counter, so afterwards a Newline token would report the line
            // it begins rather than the one it ends.
            let line = self.line;
            let tok = self.next_token()?;
            let is_eof = tok == Token::Eof;
            tokens.push(tok);
            self.lines.push(line);
            if is_eof {
                break;
            }
        }
        Ok(tokens)
    }

    /// Source line of each token from the last `tokenize` call.
    ///
    /// Kept alongside the token vector rather than inside `Token` so that the
    /// token type stays comparable and the lexer's own tests keep working.
    pub fn line_map(&self) -> &[u32] {
        &self.lines
    }

    /// The line the lexer is currently on, for error reporting.
    pub fn current_line(&self) -> u32 {
        self.line
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Literal Tests

    #[test]
    fn test_integer_literal() {
        let mut lexer = Lexer::new("X = 42");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens[1], Token::Eq);
        assert_eq!(tokens[2], Token::Integer(42));
    }

    #[test]
    fn test_float_literal_decimal() {
        let mut lexer = Lexer::new("X = 1.23456");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens[2], Token::Float(1.23456));
    }

    #[test]
    fn test_float_literal_exponent() {
        let mut lexer = Lexer::new("X = 1E5");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens[2], Token::Float(100000.0));

        let mut lexer = Lexer::new("X = 2e-3");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens[2], Token::Float(0.002));
    }

    #[test]
    fn test_float_literal_d_exponent() {
        // BASIC uses D for double-precision exponent
        let mut lexer = Lexer::new("X = 1D5");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens[2], Token::Float(100000.0));

        let mut lexer = Lexer::new("X = 2d+3");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens[2], Token::Float(2000.0));
    }

    #[test]
    fn test_hex_literal() {
        let mut lexer = Lexer::new("X = &HFF");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens[2], Token::Integer(255));

        let mut lexer = Lexer::new("X = &h10");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens[2], Token::Integer(16));
    }

    #[test]
    fn test_string_literal() {
        let mut lexer = Lexer::new("PRINT \"Hello, World!\"");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens[0], Token::Print);
        assert_eq!(tokens[1], Token::String("Hello, World!".to_string()));
    }

    #[test]
    fn test_doubled_quote_is_two_strings() {
        let mut lexer = Lexer::new("PRINT \"a\"\"b\"");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens[1], Token::String("a".to_string()));
        assert_eq!(tokens[2], Token::String("b".to_string()));
    }

    #[test]
    fn test_string_unterminated() {
        let mut lexer = Lexer::new("X$ = \"open\nPRINT");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens[2], Token::String("open".to_string()));
        assert_eq!(tokens[3], Token::Newline);
        assert_eq!(tokens[4], Token::Print);
    }

    #[test]
    fn test_legacy_operators_and_print() {
        let mut lexer = Lexer::new("? A => B =< C >< D");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens[0], Token::Print);
        assert_eq!(tokens[2], Token::Ge);
        assert_eq!(tokens[4], Token::Le);
        assert_eq!(tokens[6], Token::Ne);
    }

    #[test]
    fn test_dotted_names() {
        let mut lexer = Lexer::new("MY.VAR$ = P.X + A(1).F + .5");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens[0], Token::Ident("MY.VAR$".to_string()));
        assert_eq!(tokens[2], Token::Ident("P.X".to_string()));
        assert_eq!(tokens[8], Token::Dot);
        assert_eq!(tokens[9], Token::Ident("F".to_string()));
        assert_eq!(tokens[11], Token::Float(0.5));
    }

    // Identifier Tests

    #[test]
    fn test_identifier() {
        let mut lexer = Lexer::new("MyVar COUNTER foo123");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens[0], Token::Ident("MYVAR".to_string()));
        assert_eq!(tokens[1], Token::Ident("COUNTER".to_string()));
        assert_eq!(tokens[2], Token::Ident("FOO123".to_string()));
    }

    #[test]
    fn test_type_suffix_all() {
        let mut lexer = Lexer::new("A% B& C! D# E$");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens[0], Token::Ident("A%".to_string())); // integer
        assert_eq!(tokens[1], Token::Ident("B&".to_string())); // long
        assert_eq!(tokens[2], Token::Ident("C!".to_string())); // single
        assert_eq!(tokens[3], Token::Ident("D#".to_string())); // double
        assert_eq!(tokens[4], Token::Ident("E$".to_string())); // string
    }

    // Keyword Tests

    #[test]
    fn test_keywords_print_input() {
        let mut lexer = Lexer::new("PRINT INPUT LINE");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens[0], Token::Print);
        assert_eq!(tokens[1], Token::Input);
        assert_eq!(tokens[2], Token::Line);
    }

    #[test]
    fn test_keywords_assignment() {
        let mut lexer = Lexer::new("LET DIM");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens[0], Token::Let);
        assert_eq!(tokens[1], Token::Dim);
    }

    #[test]
    fn test_keywords_conditionals() {
        let mut lexer = Lexer::new("IF THEN ELSE ELSEIF ENDIF");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens[0], Token::If);
        assert_eq!(tokens[1], Token::Then);
        assert_eq!(tokens[2], Token::Else);
        assert_eq!(tokens[3], Token::ElseIf);
        assert_eq!(tokens[4], Token::EndIf);
    }

    #[test]
    fn test_keywords_for_loop() {
        let mut lexer = Lexer::new("FOR TO STEP NEXT");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens[0], Token::For);
        assert_eq!(tokens[1], Token::To);
        assert_eq!(tokens[2], Token::Step);
        assert_eq!(tokens[3], Token::Next);
    }

    #[test]
    fn test_keywords_while_loop() {
        let mut lexer = Lexer::new("WHILE WEND");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens[0], Token::While);
        assert_eq!(tokens[1], Token::Wend);
    }

    #[test]
    fn test_keywords_do_loop() {
        let mut lexer = Lexer::new("DO LOOP UNTIL");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens[0], Token::Do);
        assert_eq!(tokens[1], Token::Loop);
        assert_eq!(tokens[2], Token::Until);
    }

    #[test]
    fn test_keywords_control_flow() {
        let mut lexer = Lexer::new("GOTO GOSUB RETURN ON");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens[0], Token::Goto);
        assert_eq!(tokens[1], Token::Gosub);
        assert_eq!(tokens[2], Token::Return);
        assert_eq!(tokens[3], Token::On);
    }

    #[test]
    fn test_keywords_procedures() {
        let mut lexer = Lexer::new("SUB ENDSUB FUNCTION ENDFUNCTION");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens[0], Token::Sub);
        assert_eq!(tokens[1], Token::EndSub);
        assert_eq!(tokens[2], Token::Function);
        assert_eq!(tokens[3], Token::EndFunction);
    }

    #[test]
    fn test_keywords_select_case() {
        let mut lexer = Lexer::new("SELECT CASE ENDSELECT");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens[0], Token::Select);
        assert_eq!(tokens[1], Token::Case);
        assert_eq!(tokens[2], Token::EndSelect);
    }

    #[test]
    fn test_keywords_program_control() {
        let mut lexer = Lexer::new("END STOP CLS");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens[0], Token::End);
        assert_eq!(tokens[1], Token::Stop);
        assert_eq!(tokens[2], Token::Cls);
    }

    #[test]
    fn test_keywords_data() {
        let mut lexer = Lexer::new("READ RESTORE");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens[0], Token::Read);
        assert_eq!(tokens[1], Token::Restore);
    }

    /// DATA takes the rest of its line as raw text, keeping case and spacing.
    /// Reassembling from tokens would uppercase the words and renormalize the
    /// numbers, so it is captured verbatim and split by the parser.
    #[test]
    fn test_data_operand_is_raw_text() {
        let mut lexer = Lexer::new("DATA hello, 007, 1.50\nPRINT 1");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens[0], Token::DataText(" hello, 007, 1.50".to_string()));
        assert_eq!(tokens[1], Token::Newline);
        assert_eq!(tokens[2], Token::Print);
    }

    /// A colon outside quotes ends the statement; one inside is data.
    #[test]
    fn test_data_stops_at_an_unquoted_colon() {
        let mut lexer = Lexer::new("DATA 1, \"a:b\" : PRINT 2");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens[0], Token::DataText(" 1, \"a:b\" ".to_string()));
        assert_eq!(tokens[1], Token::Colon);
        assert_eq!(tokens[2], Token::Print);
    }

    /// A suffixed `Data$` is an ordinary variable, not the keyword.
    #[test]
    fn test_data_with_a_suffix_is_an_identifier() {
        let mut lexer = Lexer::new("Data$ = \"c\"");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens[0], Token::Ident("DATA$".to_string()));
        assert_eq!(tokens[1], Token::Eq);
    }

    #[test]
    fn test_keywords_logical() {
        let mut lexer = Lexer::new("AND OR NOT XOR MOD");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens[0], Token::And);
        assert_eq!(tokens[1], Token::Or);
        assert_eq!(tokens[2], Token::Not);
        assert_eq!(tokens[3], Token::Xor);
        assert_eq!(tokens[4], Token::Mod);
    }

    #[test]
    fn test_keywords_case_insensitive() {
        let mut lexer = Lexer::new("print Print PRINT PrInT");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens[0], Token::Print);
        assert_eq!(tokens[1], Token::Print);
        assert_eq!(tokens[2], Token::Print);
        assert_eq!(tokens[3], Token::Print);
    }

    // Operator Tests

    #[test]
    fn test_arithmetic_operators() {
        let mut lexer = Lexer::new("+ - * / \\ ^");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens[0], Token::Plus);
        assert_eq!(tokens[1], Token::Minus);
        assert_eq!(tokens[2], Token::Star);
        assert_eq!(tokens[3], Token::Slash);
        assert_eq!(tokens[4], Token::Backslash);
        assert_eq!(tokens[5], Token::Caret);
    }

    #[test]
    fn test_comparison_operators() {
        let mut lexer = Lexer::new("= <> < > <= >=");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens[0], Token::Eq);
        assert_eq!(tokens[1], Token::Ne);
        assert_eq!(tokens[2], Token::Lt);
        assert_eq!(tokens[3], Token::Gt);
        assert_eq!(tokens[4], Token::Le);
        assert_eq!(tokens[5], Token::Ge);
    }

    // Punctuation Tests

    #[test]
    fn test_punctuation() {
        let mut lexer = Lexer::new("( ) , ; :");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens[0], Token::LParen);
        assert_eq!(tokens[1], Token::RParen);
        assert_eq!(tokens[2], Token::Comma);
        assert_eq!(tokens[3], Token::Semicolon);
        assert_eq!(tokens[4], Token::Colon);
    }

    // Special Token Tests

    #[test]
    fn test_line_numbers() {
        let mut lexer = Lexer::new("10 PRINT\n20 END");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens[0], Token::LineNumber(10));
        assert_eq!(tokens[1], Token::Print);
        assert_eq!(tokens[2], Token::Newline);
        assert_eq!(tokens[3], Token::LineNumber(20));
        assert_eq!(tokens[4], Token::End);
    }

    #[test]
    fn test_newline() {
        let mut lexer = Lexer::new("A\nB\nC");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens[0], Token::Ident("A".to_string()));
        assert_eq!(tokens[1], Token::Newline);
        assert_eq!(tokens[2], Token::Ident("B".to_string()));
        assert_eq!(tokens[3], Token::Newline);
        assert_eq!(tokens[4], Token::Ident("C".to_string()));
        assert_eq!(tokens[5], Token::Eof);
    }

    #[test]
    fn test_eof() {
        let mut lexer = Lexer::new("");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens.len(), 1);
        assert_eq!(tokens[0], Token::Eof);
    }

    // Comment Tests

    #[test]
    fn test_rem_comment() {
        let mut lexer = Lexer::new("X = 1 REM this is a comment\nY = 2");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens[0], Token::Ident("X".to_string()));
        assert_eq!(tokens[1], Token::Eq);
        assert_eq!(tokens[2], Token::Integer(1));
        assert_eq!(tokens[3], Token::Rem); // REM comment token
        assert_eq!(tokens[4], Token::Newline); // actual \n
        assert_eq!(tokens[5], Token::Ident("Y".to_string()));
    }

    #[test]
    fn test_apostrophe_comment() {
        let mut lexer = Lexer::new("X = 1 ' this is a comment\nY = 2");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens[0], Token::Ident("X".to_string()));
        assert_eq!(tokens[1], Token::Eq);
        assert_eq!(tokens[2], Token::Integer(1));
        assert_eq!(tokens[3], Token::Newline); // ' becomes newline
        assert_eq!(tokens[4], Token::Newline); // actual \n
        assert_eq!(tokens[5], Token::Ident("Y".to_string()));
    }

    // Integration Tests

    #[test]
    fn test_for_loop_statement() {
        let mut lexer = Lexer::new("FOR I = 1 TO 10 STEP 2");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens[0], Token::For);
        assert_eq!(tokens[1], Token::Ident("I".to_string()));
        assert_eq!(tokens[2], Token::Eq);
        assert_eq!(tokens[3], Token::Integer(1));
        assert_eq!(tokens[4], Token::To);
        assert_eq!(tokens[5], Token::Integer(10));
        assert_eq!(tokens[6], Token::Step);
        assert_eq!(tokens[7], Token::Integer(2));
    }

    #[test]
    fn test_function_call() {
        let mut lexer = Lexer::new("X = SIN(1.23) + COS(0)");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens[0], Token::Ident("X".to_string()));
        assert_eq!(tokens[1], Token::Eq);
        assert_eq!(tokens[2], Token::Ident("SIN".to_string()));
        assert_eq!(tokens[3], Token::LParen);
        assert_eq!(tokens[4], Token::Float(1.23));
        assert_eq!(tokens[5], Token::RParen);
        assert_eq!(tokens[6], Token::Plus);
        assert_eq!(tokens[7], Token::Ident("COS".to_string()));
        assert_eq!(tokens[8], Token::LParen);
        assert_eq!(tokens[9], Token::Integer(0));
        assert_eq!(tokens[10], Token::RParen);
    }

    #[test]
    fn test_if_statement() {
        let mut lexer = Lexer::new("IF X > 10 AND Y < 5 THEN PRINT X");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens[0], Token::If);
        assert_eq!(tokens[1], Token::Ident("X".to_string()));
        assert_eq!(tokens[2], Token::Gt);
        assert_eq!(tokens[3], Token::Integer(10));
        assert_eq!(tokens[4], Token::And);
        assert_eq!(tokens[5], Token::Ident("Y".to_string()));
        assert_eq!(tokens[6], Token::Lt);
        assert_eq!(tokens[7], Token::Integer(5));
        assert_eq!(tokens[8], Token::Then);
        assert_eq!(tokens[9], Token::Print);
        assert_eq!(tokens[10], Token::Ident("X".to_string()));
    }

    #[test]
    fn test_print_with_separators() {
        let mut lexer = Lexer::new("PRINT A; B, C");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens[0], Token::Print);
        assert_eq!(tokens[1], Token::Ident("A".to_string()));
        assert_eq!(tokens[2], Token::Semicolon);
        assert_eq!(tokens[3], Token::Ident("B".to_string()));
        assert_eq!(tokens[4], Token::Comma);
        assert_eq!(tokens[5], Token::Ident("C".to_string()));
    }

    #[test]
    fn test_dim_array() {
        let mut lexer = Lexer::new("DIM A(10), B$(100)");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens[0], Token::Dim);
        assert_eq!(tokens[1], Token::Ident("A".to_string()));
        assert_eq!(tokens[2], Token::LParen);
        assert_eq!(tokens[3], Token::Integer(10));
        assert_eq!(tokens[4], Token::RParen);
        assert_eq!(tokens[5], Token::Comma);
        assert_eq!(tokens[6], Token::Ident("B$".to_string()));
        assert_eq!(tokens[7], Token::LParen);
        assert_eq!(tokens[8], Token::Integer(100));
        assert_eq!(tokens[9], Token::RParen);
    }

    #[test]
    fn test_colon_statement_separator() {
        let mut lexer = Lexer::new("X = 1 : Y = 2 : PRINT X");
        let tokens = lexer.tokenize().unwrap();
        assert_eq!(tokens[0], Token::Ident("X".to_string()));
        assert_eq!(tokens[1], Token::Eq);
        assert_eq!(tokens[2], Token::Integer(1));
        assert_eq!(tokens[3], Token::Colon);
        assert_eq!(tokens[4], Token::Ident("Y".to_string()));
        assert_eq!(tokens[5], Token::Eq);
        assert_eq!(tokens[6], Token::Integer(2));
        assert_eq!(tokens[7], Token::Colon);
        assert_eq!(tokens[8], Token::Print);
    }

    #[test]
    fn test_unexpected_character() {
        let mut lexer = Lexer::new("X = @");
        let result = lexer.tokenize();
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("Unexpected character"));
    }

    // The uppercase invariant

    /// Every identifier the lexer produces satisfies `normalized`, whatever
    /// case it was written in and whatever suffix it carries.
    #[test]
    fn test_every_identifier_is_normalized() {
        let mut lexer = Lexer::new("MyVar counter FOO123 a$ b% c& d! e# under_score");
        for tok in lexer.tokenize().unwrap() {
            if let Token::Ident(name) = &tok {
                assert_eq!(normalized(name), name);
            }
        }
    }

    /// And the guard is real: it fires on a name that skipped the lexer.
    ///
    /// Without this the invariant would be documented and unenforced, which is
    /// how sixty-odd call sites came to re-assert it defensively in the first
    /// place.
    #[test]
    #[should_panic(expected = "was not uppercased")]
    #[cfg(debug_assertions)]
    fn test_normalized_rejects_a_raw_name() {
        normalized("lowercase");
    }
}
