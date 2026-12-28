//! BASIC parser - produces AST from tokens

// Copyright (c) 2025-2026 Jeff Garzik
// SPDX-License-Identifier: MIT

mod ast;
mod decl;
mod expr;
mod io;
mod stmt;
#[cfg(test)]
mod tests;

pub use ast::*;
use ast::{PResult, describe_token, err, expr_to_lvalue, split_data_items};

use crate::lexer::{DataTypeWord, Token};
use std::collections::{HashMap, HashSet, VecDeque};

/// Deepest nesting the recursive-descent parser will follow.
///
/// Realistic programs never come close to this; pathological input -- thousands
/// of nested `(` or `IF`s -- would otherwise overflow the stack.
const MAX_DEPTH: u32 = 256;

// Parser

#[derive(Default)]
pub struct Parser {
    tokens: Vec<Token>,
    /// Source line of each token, parallel to `tokens`. Empty when unknown.
    lines: Vec<u32>,
    pos: usize,
    /// SUB/FUNCTION names, collected before parsing so that `Name:` at the
    /// start of a line is not mistaken for a label definition.
    declared_procs: HashSet<String>,
    /// How deep the recursive descent currently is, so that pathological input
    /// is refused rather than overflowing the stack. See [`MAX_DEPTH`].
    depth: u32,
    /// Errors found so far. Parsing continues past each one, so a program with
    /// several mistakes reports them all rather than one per compile.
    errors: Vec<LocatedParseError>,
    /// Loop names from a `NEXT I, J` still waiting to close their loops.
    ///
    /// One NEXT may close several nested loops. The innermost `parse_for` takes
    /// the first name and leaves the rest here; each enclosing block body picks
    /// the next one up before reading another token, so the terminator reaches
    /// every loop it names as the recursion unwinds outward.
    pending_next: VecDeque<String>,
    /// Every CONST parsed so far, by upper-case name, with its value when that
    /// is a whole-number literal -- what `STRING * W` may name as a width.
    ///
    /// The width has to be known while the type is parsed, and QuickBASIC
    /// requires the CONST to come first, so the parser can track them itself
    /// rather than wait for sema's folded values.
    consts: HashMap<String, Option<i64>>,
}

impl Parser {
    /// Build a parser. `lines` gives each token's source line, and may be
    /// empty when position information is unavailable.
    pub fn new(tokens: Vec<Token>, lines: Vec<u32>) -> Self {
        let (tokens, lines) = Self::split_field_names(tokens, lines);
        let declared_procs = Self::scan_proc_names(&tokens);
        Parser {
            tokens,
            lines,
            declared_procs,
            ..Default::default()
        }
    }

    /// Split `P.X` into a field access where `P` is a record variable.
    ///
    /// The lexer keeps a dot inside a name, as GW-BASIC does, so `MY.VAR` is
    /// one variable. A record's field is reached the same way, though, and
    /// QuickBASIC's rule decides: a name whose part before the dot is a record
    /// variable is that record's field. So the record variables -- names
    /// declared `AS` a TYPE anywhere -- are found first, and their dotted
    /// names split again. A name after a dot (`A(1).X.Y`) is always a field.
    pub(super) fn split_field_names(tokens: Vec<Token>, lines: Vec<u32>) -> (Vec<Token>, Vec<u32>) {
        if !tokens
            .iter()
            .any(|t| matches!(t, Token::Ident(n) if n.contains('.')))
        {
            return (tokens, lines);
        }
        let mut types = HashSet::new();
        for pair in tokens.windows(2) {
            if let (Token::Type, Token::Ident(n)) = (&pair[0], &pair[1]) {
                types.insert(n.clone());
            }
        }
        let mut records = HashSet::new();
        for (i, pair) in tokens.windows(2).enumerate() {
            let (Token::As, Token::Ident(t)) = (&pair[0], &pair[1]) else {
                continue;
            };
            if !types.contains(t) {
                continue;
            }
            // Back over an array's bounds, `A(1 TO 5) AS T`, to its name.
            let mut j = i;
            if j > 0 && tokens[j - 1] == Token::RParen {
                let mut depth = 0;
                while j > 0 {
                    j -= 1;
                    match tokens[j] {
                        Token::RParen => depth += 1,
                        Token::LParen => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                }
            }
            if let Some(Token::Ident(n)) = j.checked_sub(1).map(|k| &tokens[k]) {
                records.insert(n.clone());
            }
        }

        let mut out = Vec::with_capacity(tokens.len());
        let mut out_lines = Vec::with_capacity(lines.len());
        for (i, tok) in tokens.into_iter().enumerate() {
            let line = lines.get(i).copied();
            let split = match &tok {
                Token::Ident(n) if n.contains('.') => {
                    out.last() == Some(&Token::Dot)
                        || records.contains(n.split('.').next().unwrap_or(""))
                }
                _ => false,
            };
            if !split {
                out.push(tok);
                out_lines.extend(line);
                continue;
            }
            let Token::Ident(n) = tok else { unreachable!() };
            for (k, part) in n.split('.').enumerate() {
                if k > 0 {
                    out.push(Token::Dot);
                    out_lines.extend(line);
                }
                out.push(Token::Ident(part.to_string()));
                out_lines.extend(line);
            }
        }
        (out, out_lines)
    }

    /// Collect the names following SUB and FUNCTION, before parsing.
    ///
    /// Needed up front because a procedure may be defined after the line that
    /// calls it, and `Name:` has to be classified as a label or a call at the
    /// point it is parsed.
    pub(super) fn scan_proc_names(tokens: &[Token]) -> HashSet<String> {
        let mut names = HashSet::new();
        for pair in tokens.windows(2) {
            if matches!(pair[0], Token::Sub | Token::Function)
                && let Token::Ident(n) = &pair[1]
            {
                names.insert(n.to_uppercase());
            }
        }
        names
    }

    pub(super) fn peek(&self) -> &Token {
        self.tokens.get(self.pos).unwrap_or(&Token::Eof)
    }

    /// Look `n` tokens past the current one without consuming anything.
    pub(super) fn peek_at(&self, n: usize) -> &Token {
        self.tokens.get(self.pos + n).unwrap_or(&Token::Eof)
    }

    /// True if the token after the current one ends the statement.
    pub(super) fn next_ends_statement(&self) -> bool {
        matches!(
            self.peek_at(1),
            Token::Newline | Token::Rem | Token::Colon | Token::Eof | Token::Else
        )
    }

    /// True if a file number follows the statement word `word`: `#n`, or,
    /// as GW-BASIC also allows, a bare number or name -- unless the program
    /// has a procedure of that name, for which it is an argument.
    pub(super) fn next_is_file_number(&self, word: &str) -> bool {
        match self.peek_at(1) {
            Token::Hash => true,
            Token::Integer(_) | Token::Ident(_) => {
                !self.declared_procs.contains(word)
                    && !matches!(self.peek_at(2), Token::Eq | Token::LParen)
            }
            _ => false,
        }
    }

    /// The reason to refuse a statement that begins with the name `name`, when
    /// it is a GW-BASIC statement this compiler does not provide.
    ///
    /// Sema already refuses these names with a reason, but only once the
    /// statement has parsed, and many of them have a shape no call has:
    /// `NAME a AS b`, `CIRCLE (x, y), r`, `VIEW PRINT 1 TO 10`, `KEY(1) ON`.
    /// Those failed on the AS, the comma or the ON, so the program was told
    /// "unexpected AS" about a statement whose only problem is that it is not
    /// implemented. The parser now gives the reason itself, and the caller's
    /// usual recovery skips the rest of the statement.
    ///
    /// Two shapes keep the name, because sema already decides them: an
    /// assignment (`KEY(1) = 5`, `KEY.X = 5` on a record called KEY), and a
    /// call to the program's own SUB of that name. A label (`NAME:`) never
    /// reaches here.
    pub(super) fn unsupported_statement(&self, name: &str) -> Option<&'static str> {
        if self.declared_procs.contains(&name.to_uppercase()) || self.at_assignment() {
            return None;
        }
        crate::sema::unsupported_reason(name)
    }

    /// True if the name at the current position is the target of an
    /// assignment: `v =`, `v(...) =`, or a field path `v.f` / `v(...).f`.
    ///
    /// The same shapes `parse_assignment_or_call` takes as one, looked at
    /// without consuming anything.
    pub(super) fn at_assignment(&self) -> bool {
        let mut i = 1;
        if matches!(self.peek_at(i), Token::LParen) {
            let mut depth = 0;
            loop {
                match self.peek_at(i) {
                    Token::LParen => depth += 1,
                    Token::RParen => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    Token::Newline | Token::Colon | Token::Eof => return false,
                    _ => {}
                }
                i += 1;
            }
            i += 1;
        }
        matches!(self.peek_at(i), Token::Eq | Token::Dot)
    }

    /// True if the parenthesis at the current position opens one argument of
    /// a call statement, `D (A)` or `D (A) + 1, B`, rather than an argument
    /// list or the subscripts of an assignment target: what it encloses is
    /// not empty and has no comma of its own, and no `=` or `.` follows it.
    pub(super) fn at_parenthesized_argument(&self) -> bool {
        if matches!(self.peek_at(1), Token::RParen) {
            return false;
        }
        let mut depth = 0;
        let mut i = 0;
        loop {
            match self.peek_at(i) {
                Token::LParen => depth += 1,
                Token::RParen => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                Token::Comma if depth == 1 => return false,
                Token::Newline | Token::Colon | Token::Eof => return false,
                _ => {}
            }
            i += 1;
        }
        !matches!(self.peek_at(i + 1), Token::Eq | Token::Dot)
    }

    /// True if the token after the current one is any identifier.
    pub(super) fn next_is_ident(&self) -> bool {
        matches!(self.peek_at(1), Token::Ident(_))
    }

    /// True if something follows the current token for it to take as an operand.
    ///
    /// `ERROR` is a statement only when a number follows it. Left contextual
    /// rather than reserved so that a bare `ERROR` still reaches the
    /// UNSUPPORTED table, which is what keeps `ON ERROR GOTO` refused with a
    /// reason until it is written.
    ///
    /// Phrased as "the statement has not ended" rather than as a list of the
    /// tokens an expression may start with. That list was written out once and
    /// was already missing `NOT` and a string literal, so `ERROR NOT 0` --
    /// a perfectly ordinary GW-BASIC expression -- was refused as though the
    /// statement did not exist. This way anything else is handed to the
    /// expression parser, which either accepts it or says what is wrong with
    /// it, and a token added later needs no edit here.
    pub(super) fn next_is_an_operand(&self) -> bool {
        !matches!(
            self.peek_at(1),
            Token::Newline | Token::Colon | Token::Eof | Token::Eq
        )
    }

    /// Source line of the current token, or 0 when unknown (no line map).
    pub(super) fn cur_line(&self) -> u32 {
        self.lines.get(self.pos).copied().unwrap_or(0)
    }

    /// True if the current token begins a logical line, so that `Name:` there
    /// can be a label definition.
    pub(super) fn at_line_start(&self) -> bool {
        match self.pos.checked_sub(1) {
            None => true,
            Some(prev) => matches!(
                self.tokens.get(prev),
                Some(Token::Newline) | Some(Token::LineNumber(_)) | None
            ),
        }
    }

    /// True if `Name :` at the current position is a label definition.
    ///
    /// `Name:` is ambiguous in principle -- it could be a label, or a call to a
    /// parameterless SUB followed by the `:` statement separator. BASIC resolves
    /// this by position (a label starts a line), and we additionally refuse to
    /// read a declared procedure's name as a label, so `MySub : PRINT "x"`
    /// still calls the procedure.
    pub(super) fn at_label_definition(&self) -> bool {
        let Token::Ident(name) = self.peek() else {
            return false;
        };
        let upper = name.to_uppercase();
        matches!(self.peek_at(1), Token::Colon)
            && self.at_line_start()
            && !self.declared_procs.contains(&upper)
            && !matches!(upper.as_str(), "CLEAR" | "SLEEP" | "SHELL")
    }

    /// True if the upcoming tokens close a SELECT CASE.
    ///
    /// Two-token lookahead matters: a bare `END` inside a case body is the
    /// program-termination statement, not the start of `END SELECT`.
    pub(super) fn at_end_select(&self) -> bool {
        matches!(self.peek(), Token::EndSelect)
            || (matches!(self.peek(), Token::End) && matches!(self.peek_at(1), Token::Select))
    }

    pub(super) fn advance(&mut self) -> Token {
        let tok = self.tokens.get(self.pos).cloned().unwrap_or(Token::Eof);
        self.pos += 1;
        tok
    }

    /// Consume the next token, which must be `expected`.
    ///
    /// Matching is by variant, so a payload would be ignored -- every caller
    /// passes a payload-free token, and `token_spelling` returning `Some` for
    /// exactly those is what keeps that honest: a payload-carrying token has no
    /// fixed spelling to name in the diagnostic, and is refused here.
    pub(super) fn expect(&mut self, expected: Token) -> PResult<()> {
        let Some(wanted) = token_spelling(&expected) else {
            unreachable!("expect takes a token with a fixed spelling")
        };
        let tok = self.advance();
        if std::mem::discriminant(&tok) == std::mem::discriminant(&expected) {
            Ok(())
        } else {
            err(format!("expected {}, got {}", wanted, describe_token(&tok)))
        }
    }

    pub(super) fn skip_newlines(&mut self) {
        while matches!(self.peek(), Token::Newline | Token::Rem) {
            self.advance();
        }
    }

    /// Parse the whole program, reporting every syntax error it contains.
    ///
    /// Sema has always returned a `Vec<Diagnostic>`, so a program with five
    /// undefined names is told about all five. The parser stopped at the first
    /// error, so five typos meant five compiles. It now recovers in the same
    /// way and reports the same way.
    pub fn parse(&mut self) -> Result<Program, Vec<LocatedParseError>> {
        let program = match self.parse_program() {
            Ok(p) => p,
            // A hard error -- one recovery could not get past, such as an
            // unterminated block -- ends the parse, but whatever was already
            // collected is still worth reporting alongside it.
            Err(error) => {
                self.record(error);
                return Err(std::mem::take(&mut self.errors));
            }
        };
        if self.errors.is_empty() {
            Ok(program)
        } else {
            Err(std::mem::take(&mut self.errors))
        }
    }

    /// Note an error, giving it a line if it does not name one of its own.
    pub(super) fn record(&mut self, error: ParseError) {
        let line = error.line().unwrap_or_else(|| self.cur_line());
        self.errors.push(LocatedParseError { line, error });
    }

    /// Skip to the next place a statement could begin.
    ///
    /// Panic-mode recovery. BASIC is line-oriented, which makes this unusually
    /// reliable: a newline or a colon ends a statement no matter what went
    /// wrong before it, so the parser can pick up with the next one instead of
    /// abandoning the file. Stopping *before* the boundary rather than past it
    /// leaves any block terminator on that line to be read normally, so one bad
    /// statement inside a SUB does not also cost the END SUB.
    pub(super) fn synchronize(&mut self) {
        // Whatever a half-parsed statement left queued is meaningless now, and
        // a stale name would surface as a terminator somewhere unrelated.
        self.pending_next.clear();

        let start = self.pos;
        while !matches!(
            self.peek(),
            Token::Newline | Token::Rem | Token::Colon | Token::Eof
        ) {
            self.advance();
        }
        // If the error was already at a boundary, step over it: the caller's
        // loop would otherwise see the same token again and spin.
        if self.pos == start && !matches!(self.peek(), Token::Eof) {
            self.advance();
        }
    }

    pub(super) fn parse_program(&mut self) -> PResult<Program> {
        let mut statements = Vec::new();
        self.skip_newlines();

        while !matches!(self.peek(), Token::Eof) || !self.pending_next.is_empty() {
            // A name left over from `NEXT I, J` has no loop to close: more
            // loops were named than were open. Draining it here rather than
            // only inside the loop condition matters, because the commonest
            // shape -- `FOR I .. NEXT I, J` as the last statement -- leaves the
            // token stream at Eof with the name still queued.
            if let Some(name) = self.pending_next.pop_front() {
                let e = ParseError::Error(format!("NEXT {} without matching FOR", name));
                self.record(e);
                continue;
            }
            match self.parse_statement() {
                Ok(Parsed::Item(stmt)) => statements.push(stmt),
                // A terminator here closed nothing: there is no enclosing block
                // for it to belong to.
                Ok(Parsed::End(end)) => {
                    // Once anything has gone wrong, a stray terminator says
                    // nothing useful: it is usually the perfectly good closer
                    // of a block whose *header* failed, so reporting it blames
                    // a FOR that is sitting right there. Suppress after the
                    // first error, report it in a clean program.
                    if self.errors.is_empty() {
                        let e = ParseError::Error(format!(
                            "{} without matching {}",
                            end.keyword(),
                            end.opener()
                        ));
                        self.record(e);
                    }
                    self.synchronize();
                }
                Err(e) => {
                    self.record(e);
                    self.synchronize();
                }
            }
            self.skip_newlines();
        }

        Ok(Program { statements })
    }

    /// Parse the statements of a block, up to and including its terminator.
    ///
    /// Every block-bearing construct shares this. `opener` names the construct
    /// and `closer` the keyword it needs, for the diagnostic when end of file
    /// arrives first -- none of the seven hand-written loops this replaces
    /// checked for EOF at all. They terminated only because an unrecognised
    /// token became "Unexpected token: Eof", so an unterminated SUB blamed the
    /// last line of the file and named nothing.
    pub(super) fn parse_block_body(
        &mut self,
        opener: &str,
        closer: &str,
        opener_line: u32,
    ) -> PResult<(Vec<Stmt>, BlockEnd)> {
        let mut body = Vec::new();
        loop {
            // A `NEXT I, J` left names here for the enclosing loops. Take one
            // before looking at the token stream at all -- the NEXT has already
            // been consumed, so the next real token is whatever followed it,
            // and at the end of a program that is Eof. Checking after the guard
            // below would report "FOR is missing its NEXT" with the terminator
            // sitting right there.
            if let Some(name) = self.pending_next.pop_front() {
                return Ok((body, BlockEnd::Next(vec![name])));
            }
            if matches!(self.peek(), Token::Eof) {
                return Err(ParseError::ErrorAt(
                    opener_line,
                    format!("{} is missing its {}", opener, closer),
                ));
            }
            match self.parse_statement() {
                Ok(Parsed::Item(stmt)) => body.push(stmt),
                Ok(Parsed::End(end)) => return Ok((body, end)),
                // Recover here as well as at the top level, so a mistake inside
                // a block costs that statement rather than the whole block --
                // otherwise the error would propagate out, the block's own
                // terminator would be left stranded, and the reader would get a
                // cascade of complaints about a SUB that was perfectly closed.
                Err(e) => {
                    self.record(e);
                    self.synchronize();
                }
            }
            self.skip_newlines();
        }
    }

    /// A block body that must end with exactly one terminator, named by `want`.
    ///
    /// `want` is matched by variant, so a payload-free value stands in for the
    /// whole family; it also supplies the keyword for both diagnostics.
    pub(super) fn parse_block(
        &mut self,
        want: BlockEnd,
        opener: &str,
        opener_line: u32,
    ) -> PResult<Vec<Stmt>> {
        let (body, end) = self.parse_block_body(opener, want.keyword(), opener_line)?;
        if std::mem::discriminant(&end) != std::mem::discriminant(&want) {
            return Err(ParseError::ErrorAt(
                opener_line,
                format!(
                    "{} needs {} to close it, but {} came first",
                    opener,
                    want.keyword(),
                    end.keyword()
                ),
            ));
        }
        Ok(body)
    }

    /// Parse one statement, tagging it with the line it started on.
    pub(super) fn parse_statement(&mut self) -> PResult<Parsed<Stmt>> {
        let line = self.cur_line();
        Ok(match self.parse_statement_kind()? {
            Parsed::Item(kind) => Parsed::Item(Stmt { line, kind }),
            Parsed::End(end) => Parsed::End(end),
        })
    }

    /// Parse one statement that is known not to close a block.
    ///
    /// Used where a terminator would be meaningless -- the branches of a
    /// single-line IF -- so the caller does not have to invent a diagnostic.
    pub(super) fn parse_inner_statement(&mut self) -> PResult<Stmt> {
        match self.parse_statement()? {
            Parsed::Item(stmt) => Ok(stmt),
            Parsed::End(end) => err(format!(
                "{} without matching {}",
                end.keyword(),
                end.opener()
            )),
        }
    }

    pub(super) fn parse_statement_kind(&mut self) -> PResult<Parsed<StmtKind>> {
        self.depth += 1;
        let r = self.parse_statement_kind_inner();
        self.depth -= 1;
        r
    }

    pub(super) fn parse_statement_kind_inner(&mut self) -> PResult<Parsed<StmtKind>> {
        if self.depth > MAX_DEPTH {
            return err(format!("nesting is too deep (limit {} levels)", MAX_DEPTH));
        }

        // Skip any run of separators and blank lines before the statement
        // proper. Each of these used to recurse. That is a tail call, so a
        // release build optimized it away and only a debug build overflowed on
        // a long run of colons -- the worst way to hold a bug, since CI runs
        // `cargo test --release`. A loop costs no stack in any profile.
        while matches!(self.peek(), Token::Colon | Token::Newline | Token::Rem) {
            self.advance();
        }

        // A block-closing keyword belongs to the construct that opened the
        // block, so hand it back rather than parsing it as a statement.
        if let Some(end) = self.try_block_end()? {
            return Ok(Parsed::End(end));
        }

        // Handle line numbers as labels
        if let Token::LineNumber(n) = self.peek().clone() {
            self.advance();
            return Ok(Parsed::Item(StmtKind::Label(n)));
        }

        // A named label definition: `Retry:` at the start of a line.
        if self.at_label_definition() {
            let Token::Ident(name) = self.advance() else {
                unreachable!("at_label_definition checked for an identifier")
            };
            self.advance(); // consume ':'
            return Ok(Parsed::Item(StmtKind::LabelName(name)));
        }

        let kind = match self.peek().clone() {
            Token::Print => self.parse_print(false),
            Token::Write => self.parse_print(true),
            Token::Swap => self.parse_swap(),
            Token::Const => self.parse_const(),
            Token::Exit => self.parse_exit(),
            Token::Def => self.parse_def_fn(),
            Token::Option => self.parse_option_base(),
            Token::Input => self.parse_input(),
            Token::Line => self.parse_line_input(),
            Token::Let => self.parse_let(),
            Token::If => self.parse_if(),
            Token::For => self.parse_for(),
            Token::While => self.parse_while(),
            Token::Do => self.parse_do_loop(),
            Token::Goto => self.parse_goto(),
            Token::Gosub => self.parse_gosub(),
            Token::Return => {
                self.advance();
                let target = if matches!(
                    self.peek(),
                    Token::Integer(_) | Token::LineNumber(_) | Token::Ident(_)
                ) {
                    Some(self.parse_goto_target()?)
                } else {
                    None
                };
                Ok(StmtKind::Return(target))
            }
            Token::On => self.parse_on_goto(),
            Token::Dim => self.parse_dim(),
            Token::Redim => self.parse_redim(),
            Token::Type => self.parse_type_def(),
            Token::Sub => self.parse_sub(),
            Token::Function => self.parse_function(),
            Token::DataText(text) => self.parse_data(&text),
            Token::Read => self.parse_read(),
            Token::DefType(w) => self.parse_def_type(w),
            Token::Beep => {
                self.advance();
                Ok(StmtKind::Beep)
            }
            // SYSTEM ends the program, which is what END already means.
            Token::System => {
                self.advance();
                Ok(StmtKind::End)
            }
            Token::Locate => self.parse_locate(),
            Token::Color => self.parse_color(),
            Token::Randomize => self.parse_randomize(),
            Token::Resume => self.parse_resume(),
            Token::Restore => self.parse_restore(),
            Token::Cls => self.parse_cls(),
            Token::Open => self.parse_open(),
            Token::Close => self.parse_close(),
            // `try_block_end` has already taken END followed by IF, SUB,
            // FUNCTION or SELECT, so a bare END is the statement.
            Token::End => {
                self.advance();
                Ok(StmtKind::End)
            }
            Token::Stop => {
                self.advance();
                Ok(StmtKind::Stop)
            }
            Token::Select => self.parse_select_case(),
            // `parse_select_case` consumes CASE itself, so a CASE reaching here
            // is always outside any SELECT CASE.
            Token::Case => err("CASE without matching SELECT CASE"),
            Token::Ident(ref n) => {
                // The random-access statements lead with a name rather than a
                // reserved word. Each is recognised only in a shape that an
                // assignment or a call could not take -- `FIELD #`, `LSET v =`
                // -- so programs may still use these names for their own
                // variables and procedures.
                match n.to_uppercase().as_str() {
                    "GO" if matches!(self.peek_at(1), Token::To) => {
                        self.advance();
                        self.advance();
                        Ok(StmtKind::Goto(self.parse_goto_target()?))
                    }
                    "GO" if matches!(self.peek_at(1), Token::Sub) => {
                        self.advance();
                        self.advance();
                        Ok(StmtKind::Gosub(self.parse_goto_target()?))
                    }
                    "CLEAR" if !self.at_assignment() && !self.declared_procs.contains("CLEAR") => {
                        self.parse_clear()
                    }
                    "FIELD" if self.next_is_file_number(n) => self.parse_field(),
                    "GET" if self.next_is_file_number(n) => self.parse_get_put(false),
                    "PUT" if self.next_is_file_number(n) => self.parse_get_put(true),
                    "SEEK" if self.next_is_file_number(n) => self.parse_seek(),
                    "LOCK" if self.next_is_file_number(n) => self.parse_lock(false),
                    "UNLOCK" if self.next_is_file_number(n) => self.parse_lock(true),
                    "CALL" if self.next_is_ident() => self.parse_call(),
                    "ERASE" if self.next_is_ident() => self.parse_erase(),
                    "ERROR" if self.next_is_an_operand() => self.parse_raise_error(),
                    "LSET" if self.next_is_ident() => self.parse_set_field(false),
                    "RSET" if self.next_is_ident() => self.parse_set_field(true),
                    "DECLARE" if matches!(self.peek_at(1), Token::Sub | Token::Function) => {
                        self.parse_declare()
                    }
                    "WIDTH" if !matches!(self.peek_at(1), Token::Eq) => self.parse_width(),
                    "SHARED" if self.next_is_ident() => {
                        self.advance();
                        Ok(StmtKind::Shared(self.parse_scope_items()?))
                    }
                    "STATIC" if self.next_is_ident() => {
                        self.advance();
                        Ok(StmtKind::Static(self.parse_scope_items()?))
                    }
                    // RESET closes every file, which is what a bare CLOSE does.
                    "RESET" if self.next_ends_statement() => {
                        self.advance();
                        Ok(StmtKind::Close(Vec::new()))
                    }
                    // OS, filesystem, environment, shell, and sleep statements:
                    // contextual so variables/SUBs named NAME$, SLEEP, etc. stay valid.
                    "KILL" if !self.at_assignment() && !self.declared_procs.contains("KILL") => {
                        self.parse_kill()
                    }
                    "NAME"
                        if !self.at_assignment()
                            && !self.declared_procs.contains("NAME")
                            && self.next_is_an_operand() =>
                    {
                        self.parse_name()
                    }
                    "MKDIR" if !self.at_assignment() && !self.declared_procs.contains("MKDIR") => {
                        self.parse_mkdir()
                    }
                    "RMDIR" if !self.at_assignment() && !self.declared_procs.contains("RMDIR") => {
                        self.parse_rmdir()
                    }
                    "CHDIR" if !self.at_assignment() && !self.declared_procs.contains("CHDIR") => {
                        self.parse_chdir()
                    }
                    "ENVIRON"
                        if !self.at_assignment() && !self.declared_procs.contains("ENVIRON") =>
                    {
                        self.parse_environ()
                    }
                    "SHELL" if !self.at_assignment() && !self.declared_procs.contains("SHELL") => {
                        self.parse_shell()
                    }
                    "SLEEP" if !self.at_assignment() && !self.declared_procs.contains("SLEEP") => {
                        self.parse_sleep()
                    }
                    // TIMER ON / OFF / STOP switch event trapping.
                    "TIMER"
                        if matches!(self.peek_at(1), Token::On | Token::Stop)
                            || matches!(self.peek_at(1), Token::Ident(w) if w.eq_ignore_ascii_case("OFF")) =>
                    {
                        err("TIMER ON, OFF and STOP control event trapping, which is not supported")
                    }
                    _ => match self.unsupported_statement(n) {
                        Some(why) => Err(ParseError::Refused(
                            format!("'{}' is not supported", n.to_uppercase()),
                            why.to_string(),
                        )),
                        None => self.parse_assignment_or_call(),
                    },
                }
            }
            // Newline and Colon are consumed by the skip loop above, so
            // reaching here means the statement itself is unrecognised.
            _ => err(format!(
                "unexpected {} at the start of a statement",
                describe_token(self.peek())
            )),
        }?;
        Ok(Parsed::Item(kind))
    }

    /// Consume a block-closing keyword if one is next, leaving the position
    /// untouched otherwise.
    ///
    /// `END` is the awkward one: alone it terminates the program, and only the
    /// token after it decides. `NEXT` swallows its optional control variable,
    /// and `LOOP`/`ELSEIF` carry the condition they were written with, so that
    /// a terminator can never be separated from its expression.
    pub(super) fn try_block_end(&mut self) -> PResult<Option<BlockEnd>> {
        let end = match self.peek().clone() {
            Token::End => {
                let closes = match self.peek_at(1) {
                    Token::If => BlockEnd::EndIf,
                    Token::Sub => BlockEnd::EndSub,
                    Token::Function => BlockEnd::EndFunction,
                    Token::Select => BlockEnd::EndSelect,
                    // A bare END is the program-termination statement.
                    _ => return Ok(None),
                };
                self.advance();
                self.advance();
                closes
            }
            Token::EndIf => {
                self.advance();
                BlockEnd::EndIf
            }
            Token::EndSub => {
                self.advance();
                BlockEnd::EndSub
            }
            Token::EndFunction => {
                self.advance();
                BlockEnd::EndFunction
            }
            Token::EndSelect => {
                self.advance();
                BlockEnd::EndSelect
            }
            Token::Next => {
                self.advance();
                // `NEXT`, `NEXT I` or `NEXT I, J, ...`. The names used to be
                // swallowed and discarded, so a NEXT could close a loop it did
                // not name and a list was a syntax error.
                let mut names = Vec::new();
                while let Token::Ident(name) = self.peek().clone() {
                    self.advance();
                    names.push(name);
                    if matches!(self.peek(), Token::Comma) {
                        self.advance();
                    } else {
                        break;
                    }
                }
                BlockEnd::Next(names)
            }
            Token::Wend => {
                self.advance();
                BlockEnd::Wend
            }
            Token::Loop => {
                self.advance();
                match self.peek() {
                    Token::While => {
                        self.advance();
                        BlockEnd::LoopWhile(self.parse_expression()?)
                    }
                    Token::Until => {
                        self.advance();
                        BlockEnd::LoopUntil(self.parse_expression()?)
                    }
                    _ => BlockEnd::Loop,
                }
            }
            Token::Else => {
                self.advance();
                BlockEnd::Else
            }
            Token::ElseIf => {
                self.advance();
                let cond = self.parse_expression()?;
                self.expect(Token::Then)?;
                BlockEnd::ElseIf(cond)
            }
            _ => return Ok(None),
        };
        Ok(Some(end))
    }
}
