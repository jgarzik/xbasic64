//! Tests for programs the compiler must reject, and for runtime abort behavior.
//!
//! These use the negative-testing helpers in `common`: `compile_only` for
//! "must be rejected", and `compile_and_run_raw` for "produced this output,
//! then aborted with this exit code".

// Copyright (c) 2025-2026 Jeff Garzik
// SPDX-License-Identifier: MIT

use crate::common::{compile_and_run, compile_and_run_flags, compile_and_run_raw, compile_only};

/// The harness itself must be able to tell a rejected program from an accepted one.
#[test]
fn test_harness_detects_rejection() {
    // A syntactically valid program compiles.
    compile_only("PRINT 1\n").expect("valid program should compile");

    // A malformed one does not, and the diagnostic is available for assertions.
    let err = compile_only("IF THEN\n").expect_err("malformed program should be rejected");
    assert!(
        err.contains("error") || err.contains("Error"),
        "expected a diagnostic, got stdout={:?} stderr={:?}",
        err.stdout,
        err.stderr
    );
    assert!(
        err.is_clean_rejection(),
        "expected a clean rejection (exit 1), not a panic; exit={:?} stderr={}",
        err.exit_code,
        err.stderr
    );
}

/// The harness must expose stdout, stderr, and the exit code independently.
#[test]
fn test_harness_captures_exit_code_and_streams() {
    let run = compile_and_run_raw("PRINT \"before\"\n", "").expect("should compile");
    assert_eq!(run.lines(), vec!["before"], "stdout captured");
    assert_eq!(run.exit_code, Some(0), "normal termination is exit 0");
    assert!(
        run.stderr.is_empty(),
        "a successful program writes nothing to stderr, got {:?}",
        run.stderr
    );
}

/// A program reading stdin must see a clean EOF when no input is supplied,
/// rather than blocking or inheriting the terminal.
#[test]
fn test_harness_supplies_empty_stdin() {
    let run = compile_and_run_raw("INPUT N\nPRINT \"read\"\n", "").expect("should compile");
    assert_eq!(
        run.lines(),
        // The promptless INPUT prints `? `, which shares the line with the
        // PRINT that follows it.
        vec!["? read"],
        "program ran to completion at EOF"
    );
    assert_eq!(run.exit_code, Some(0));
}

/// GOSUB inside SELECT CASE must link: `preprocess` has to see the nested body
/// to know the GOSUB return stack is needed. Regression test for the
/// `_gosub_sp` undefined-reference bug.
#[test]
fn test_gosub_inside_select_case() {
    let run = compile_and_run_raw(
        r#"
X = 1
SELECT CASE X
CASE 1
GOSUB 100
END SELECT
END
100 PRINT "in subroutine"
RETURN
"#,
        "",
    )
    .expect("GOSUB inside SELECT CASE should compile and link");
    assert_eq!(run.lines(), vec!["in subroutine"], "gosub body ran");
    assert_eq!(run.exit_code, Some(0));
}

/// DATA inside SELECT CASE must be collected into the DATA table, exactly as it
/// is when nested inside IF.
#[test]
fn test_data_inside_select_case() {
    let run = compile_and_run_raw(
        r#"
X = 1
SELECT CASE X
CASE 1
DATA 42
END SELECT
READ A
PRINT A
"#,
        "",
    )
    .expect("DATA inside SELECT CASE should compile");
    assert_eq!(
        run.lines(),
        vec!["42"],
        "DATA in SELECT CASE must be collected"
    );
}

/// GOSUB and DATA nested inside a SELECT CASE that is itself nested inside
/// another block: the statement walker must recurse all the way down.
#[test]
fn test_nested_select_case_collection() {
    let run = compile_and_run_raw(
        r#"
X = 1
IF X = 1 THEN
SELECT CASE X
CASE 1
GOSUB 200
DATA 7
END SELECT
END IF
READ V
PRINT V
END
200 PRINT "nested"
RETURN
"#,
        "",
    )
    .expect("nested SELECT CASE contents should be collected");
    assert_eq!(run.lines(), vec!["nested", "7"]);
}

/// An unmatched block terminator must produce a readable diagnostic naming the
/// construct it needed, not leak the parser's internal signalling. These used
/// to surface as `Parse error: CASE:Literal(Integer(1))` and `Parse error: NEXT`.
#[test]
fn test_unmatched_block_terminators_diagnose_clearly() {
    let cases = [
        ("END SELECT\n", "END SELECT without matching SELECT CASE"),
        ("CASE 1\n", "CASE without matching SELECT CASE"),
        ("NEXT I\n", "NEXT without matching FOR"),
        ("WEND\n", "WEND without matching WHILE"),
        ("LOOP\n", "LOOP without matching DO"),
        ("END SUB\n", "END SUB without matching SUB"),
        ("END FUNCTION\n", "END FUNCTION without matching FUNCTION"),
        ("ELSE\n", "ELSE without matching IF"),
        ("END IF\n", "END IF without matching IF"),
    ];
    for (source, expected) in cases {
        let e = compile_only(source)
            .expect_err(&format!("{source:?} should be rejected, but it compiled"));
        assert!(
            e.contains(expected),
            "for {source:?} expected {expected:?}, got stderr: {}",
            e.stderr
        );
        assert!(
            e.is_clean_rejection(),
            "{source:?} should be diagnosed, not panic; exit={:?}",
            e.exit_code
        );
    }
}

/// A bare `END` inside a SELECT CASE body is the program-termination statement,
/// not the start of `END SELECT`. Distinguishing them needs two-token lookahead;
/// without it this failed with "Expected Select, got Newline".
#[test]
fn test_end_statement_inside_select_case_body() {
    let run = compile_and_run_raw(
        r#"
X = 1
SELECT CASE X
CASE 1
PRINT "in case"
END
END SELECT
PRINT "unreachable"
"#,
        "",
    )
    .expect("a bare END inside a CASE body should parse");
    assert_eq!(run.lines(), vec!["in case"], "END terminated the program");
    assert_eq!(run.exit_code, Some(0));
}

/// The ENDSELECT spelling and a nested block inside a case body must both still
/// work after the lookahead change.
#[test]
fn test_select_case_terminator_spellings() {
    let run = compile_and_run_raw(
        r#"
X = 2
SELECT CASE X
CASE 1
PRINT "one"
CASE 2
IF X = 2 THEN
PRINT "two"
END IF
END SELECT
PRINT "after"
"#,
        "",
    )
    .expect("nested IF inside a case body should parse");
    assert_eq!(run.lines(), vec!["two", "after"]);
}

/// Helper: a program must be rejected with a diagnostic containing `expected`,
/// and must be rejected cleanly rather than by panicking.
fn expect_rejected(source: &str, expected: &str) {
    let e = compile_only(source).expect_err(&format!(
        "expected rejection of:\n{source}\nbut it compiled"
    ));
    assert!(
        e.contains(expected),
        "expected {expected:?} in diagnostics for:\n{source}\ngot stderr:\n{}",
        e.stderr
    );
    assert!(
        e.is_clean_rejection(),
        "should be diagnosed, not panic; exit={:?} stderr:\n{}",
        e.exit_code,
        e.stderr
    );
}

/// Unknown names used to reach the linker as `_proc_<NAME>`, producing
/// `ld: undefined reference to _proc_PRIN`. They are now diagnosed by name.
#[test]
fn test_unknown_names_are_diagnosed() {
    expect_rejected("PRIN \"hello\"\n", "unknown subroutine 'PRIN'");
    expect_rejected("PRIN \"hello\"\n", "did you mean 'PRINT'?");
    expect_rejected("NoSuchSub(1)\n", "unknown subroutine 'NOSUCHSUB'");
}

/// An array no DIM declares is created by its first use, as in GW-BASIC,
/// with as many dimensions as that use has subscripts, each 0 to 10. It used
/// to be refused. A later use with another number of subscripts is still an
/// error, and so is a subscript past 10.
#[test]
fn test_an_undeclared_array_is_created_by_its_use() {
    let output = compile_and_run(
        "A(0) = 1\nA(10) = 2\nB$(3, 4) = \"x\"\nPRINT A(0); A(10); A(5); B$(3, 4); UBOUND(A); UBOUND(B$, 2)\n",
    )
    .unwrap();
    assert_eq!(output.trim(), "1  2  0 x 10  10");
    expect_rejected(
        "DIM M(3,3)\nPRINT M(1)\n",
        "array 'M' has 2 dimensions, but 1 subscript was given",
    );
    expect_rejected(
        "N(1) = 0\nPRINT N(1, 2)\n",
        "'N' was created by its first use, on line 1",
    );
    expect_runtime_error("A(11) = 1\n", &[], "Subscript out of range");
}

/// A mistyped function is an array too, as in GW-BASIC -- but a name close to
/// a function or a procedure is worth a warning, and the program compiles.
#[test]
fn test_an_array_named_like_a_function_is_warned_about() {
    let tmp = tempfile::TempDir::new().unwrap();
    let bas = tmp.path().join("w.bas");
    std::fs::write(&bas, "PRINT SQRT(4)\n").unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_xbasic64"))
        .arg(&bas)
        .arg("-o")
        .arg(tmp.path().join("w"))
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(
        stderr.contains("warning: 'SQRT' is not a function"),
        "{stderr}"
    );
    assert!(stderr.contains("did you mean 'SQR'?"), "{stderr}");
}

/// Argument counts are checked for both user procedures and builtins.
#[test]
fn test_argument_count_is_checked() {
    expect_rejected(
        "SUB T(A, B)\nPRINT A\nEND SUB\nT(1)\n",
        "'T' expects 2 arguments, but 1 was given",
    );
    expect_rejected(
        "SUB T(A)\nPRINT A\nEND SUB\nT(1, 2)\n",
        "'T' expects 1 argument, but 2 were given",
    );
    expect_rejected(
        "PRINT LEFT$(\"abc\")\n",
        "'LEFT$' expects 2 arguments, but 1 was given",
    );
}

/// Mixing strings and numbers used to panic in gen_coercion.
#[test]
fn test_type_mismatches_are_diagnosed() {
    expect_rejected("A = \"hello\"\n", "cannot assign string value to numeric");
    expect_rejected("A$ = 42\n", "cannot assign numeric value to string");
    expect_rejected(
        "PRINT 1 + \"a\"\n",
        "cannot mix string and numeric operands",
    );
    expect_rejected(
        "PRINT \"a\" * \"b\"\n",
        "operator * cannot be applied to strings",
    );
}

/// A SUB has no value, and a FUNCTION's result cannot be silently discarded.
#[test]
fn test_procedure_kind_is_checked() {
    expect_rejected(
        "FUNCTION F(N)\nF = N\nEND FUNCTION\nF(1)\n",
        "is a FUNCTION",
    );
    expect_rejected(
        "SUB S(N)\nPRINT N\nEND SUB\nPRINT S(1)\n",
        "is a SUB and has no value",
    );
}

/// Branch targets must exist. Previously an undefined one became a link error.
#[test]
fn test_branch_targets_are_checked() {
    expect_rejected(
        "GOTO Nowhere\nPRINT \"x\"\n",
        "target 'NOWHERE' is not defined",
    );
    expect_rejected("GOTO 999\nPRINT \"x\"\n", "target line 999 does not exist");
    expect_rejected(
        "GOTO Finsh\nFinish:\nPRINT \"done\"\n",
        "did you mean 'FINISH'?",
    );
    expect_rejected("Foo:\nFoo:\nPRINT \"x\"\n", "duplicate label 'FOO'");
}

/// Diagnostics carry the source line of the offending statement.
#[test]
fn test_diagnostics_report_source_line() {
    let e = compile_only("PRINT 1\nPRINT 2\nPRIN 3\n").expect_err("should be rejected");
    assert!(
        e.contains(":3: error:"),
        "expected the error on line 3, got:\n{}",
        e.stderr
    );
}

/// Helper: a program must run, produce `stdout_lines`, then abort with the
/// given message on stderr and a nonzero exit code.
fn expect_runtime_error(source: &str, stdout_lines: &[&str], message: &str) {
    let run = compile_and_run_raw(source, "").expect("should compile");
    assert_eq!(run.lines(), stdout_lines, "output before the abort");
    assert!(
        run.stderr.contains(message),
        "expected {message:?} on stderr, got {:?}",
        run.stderr
    );
    assert_eq!(
        run.exit_code,
        Some(1),
        "a runtime error exits 1; stderr was {:?}",
        run.stderr
    );
}

/// An out-of-range subscript used to corrupt memory or segfault.
#[test]
fn test_array_bounds_are_checked() {
    expect_runtime_error(
        "DIM A(5)\nPRINT \"before\"\nA(99) = 1\nPRINT \"after\"\n",
        &["before"],
        "Subscript out of range",
    );
    // A negative index is caught by the same unsigned compare.
    expect_runtime_error(
        "DIM A(5)\nI = -1\nPRINT A(I)\n",
        &[],
        "Subscript out of range",
    );
    expect_runtime_error(
        "DIM M(2,2)\nPRINT \"before\"\nPRINT M(1,9)\n",
        &["before"],
        "Subscript out of range",
    );
}

/// Indexing right at the declared bound is legal: DIM A(5) has 6 elements.
#[test]
fn test_array_bounds_allow_the_declared_bound() {
    let run = compile_and_run_raw("DIM A(5)\nA(5) = 42\nA(0) = 1\nPRINT A(5)\n", "")
        .expect("should compile");
    assert_eq!(run.lines(), vec!["42"]);
    assert_eq!(run.exit_code, Some(0));
}

/// Integer division and MOD by zero used to raise SIGFPE; float division
/// yielded infinity and carried on.
#[test]
fn test_division_by_zero_is_checked() {
    expect_runtime_error(
        "PRINT \"before\"\nPRINT 1 \\ 0\n",
        &["before"],
        "Division by zero",
    );
    expect_runtime_error(
        "PRINT \"before\"\nPRINT 1 MOD 0\n",
        &["before"],
        "Division by zero",
    );
    expect_runtime_error(
        "PRINT \"before\"\nPRINT 1 / 0\n",
        &["before"],
        "Division by zero",
    );
    expect_runtime_error("Z = 0\nPRINT 5 / Z\n", &[], "Division by zero");
}

/// SQR of a negative and LOG of a non-positive argument used to yield NaN or
/// -inf, which printed as a meaningless huge integer.
#[test]
fn test_math_domain_is_checked() {
    expect_runtime_error("PRINT SQR(-1)\n", &[], "Illegal function call");
    expect_runtime_error("PRINT LOG(0)\n", &[], "Illegal function call");
    expect_runtime_error("PRINT LOG(-1)\n", &[], "Illegal function call");
}

/// An array used before its DIM runs is created by the use, 0 to 10, as in
/// GW-BASIC -- and the DIM, finding it there, is "Duplicate definition" (10).
/// The use used to be the error "Array used before DIM".
#[test]
fn test_use_before_dim_creates_the_array() {
    let run = compile_and_run_raw("SUB T\nSHARED A()\nPRINT A(0)\nEND SUB\nT\nDIM A(3)\n", "")
        .expect("should compile");
    assert_eq!(run.lines(), vec!["0"]);
    assert!(
        run.stderr.contains("Duplicate definition in 6"),
        "{}",
        run.stderr
    );
    assert_eq!(run.exit_code, Some(1));
}

/// The diagnostic names the BASIC line the fault occurred on.
#[test]
fn test_runtime_error_reports_line() {
    let run = compile_and_run_raw("DIM A(2)\nPRINT \"x\"\nA(9) = 1\n", "").expect("should compile");
    assert!(
        run.stderr.contains("in 3"),
        "expected the failing line in the message, got {:?}",
        run.stderr
    );
}

/// `ERROR n` raises the numbered error, with GW-BASIC's own numbering.
///
/// The numbers are the interface: a listing writes `IF ERR = 53 THEN` and
/// means "file not found". Raising by number is the half of that which works
/// without a handler, and it is what pins the table.
#[test]
fn test_error_statement_raises_by_number() {
    for (source, message) in [
        ("ERROR 5\n", "Illegal function call"),
        ("ERROR 6\n", "Overflow"),
        ("ERROR 7\n", "Out of memory"),
        ("ERROR 9\n", "Subscript out of range"),
        ("ERROR 11\n", "Division by zero"),
        ("ERROR 50\n", "FIELD overflow"),
        ("ERROR 52\n", "Bad file number"),
        ("ERROR 53\n", "File not found"),
        ("ERROR 54\n", "Bad file mode"),
        ("ERROR 55\n", "File already open"),
        ("ERROR 62\n", "Input past end of file"),
        ("ERROR 70\n", "Permission denied"),
    ] {
        let run = compile_and_run_raw(source, "").expect("should compile");
        assert!(
            run.stderr.contains(message),
            "ERROR should raise {message:?}, got {:?}",
            run.stderr
        );
        assert_eq!(run.exit_code, Some(1), "a raised error still aborts");
    }
}

/// A number the table does not know is still an error, and says so.
#[test]
fn test_error_statement_with_an_unknown_number() {
    let run = compile_and_run_raw("ERROR 200\n", "").expect("should compile");
    assert!(
        run.stderr.contains("Unprintable error"),
        "GW-BASIC's own wording for a code it has no message for: {:?}",
        run.stderr
    );
    assert_eq!(run.exit_code, Some(1));
}

/// The raised error carries the line, like any other.
#[test]
fn test_error_statement_reports_its_line() {
    let run = compile_and_run_raw("10 PRINT \"x\"\n20 ERROR 11\n", "").expect("should compile");
    assert!(
        run.stderr.contains("in 20"),
        "expected the BASIC line, got {:?}",
        run.stderr
    );
}

/// The operand is evaluated, not just a literal.
#[test]
fn test_error_statement_takes_an_expression() {
    let run = compile_and_run_raw("N = 50\nERROR N + 3\n", "").expect("should compile");
    assert!(
        run.stderr.contains("File not found"),
        "53 should come out of the expression: {:?}",
        run.stderr
    );
}

/// GW-BASIC restricts the code to 1..255, and so does this.
#[test]
fn test_error_statement_rejects_a_code_out_of_range() {
    for source in ["ERROR 0\n", "ERROR 256\n", "ERROR -1\n"] {
        let run = compile_and_run_raw(source, "").expect("should compile");
        assert!(
            run.stderr.contains("Illegal function call"),
            "{source:?} should be refused at run time, got {:?}",
            run.stderr
        );
    }
}

/// A bad numeric operand is diagnosed, not a compiler panic.
///
/// `check_stmt` has a wildcard, so nothing forced an arm for a new statement
/// and the operands of four of them were never checked at all. `ERROR
/// NoSuchFn(1)` reached the codegen line that asserts "sema checked the array
/// is declared" -- it had not -- and `LOCATE A$, 1` reached the
/// implicit-String-conversion panic. A builtin's arguments were always
/// checked, which is why `SQR(A$)` says so properly; a statement's were not.
/// Turning panics into diagnostics is the point of that pass.
#[test]
fn test_numeric_operands_are_checked_not_panicked_on() {
    for (source, expect) in [
        ("A$ = \"x\"\nERROR A$\n", "ERROR needs a number"),
        ("ERROR \"boom\"\n", "ERROR needs a number"),
        ("ERROR NoSuchFn$(1)\n", "ERROR needs a number"),
        // The same hole, and the same fix, for every statement that takes a
        // bare numeric operand. All four were added in the last two batches.
        ("A$ = \"x\"\nLOCATE A$, 1\n", "LOCATE needs a number"),
        ("A$ = \"x\"\nCOLOR 1, A$\n", "COLOR needs a number"),
        ("A$ = \"x\"\nRANDOMIZE A$\n", "RANDOMIZE needs a number"),
        ("LOCATE NoSuchFn$(1), 1\n", "LOCATE needs a number"),
        ("RANDOMIZE NoSuchFn$(1)\n", "RANDOMIZE needs a number"),
    ] {
        let err =
            compile_only(source).expect_err(&format!("{} must be refused", source.escape_debug()));
        assert!(
            err.is_clean_rejection(),
            "must be diagnosed, not panic: {}",
            err.stderr
        );
        assert!(
            err.contains(expect),
            "expected {expect:?} in the diagnostic, got: {}",
            err.stderr
        );
    }
}

/// Any expression may be the error number, including one that starts with NOT.
///
/// The token test that decides whether `ERROR` leads a statement listed the
/// tokens an expression can start with, and missed `NOT` and a string literal.
/// `ERROR NOT 0` was then refused as though the statement did not exist.
#[test]
fn test_error_statement_accepts_any_expression_shape() {
    // NOT 0 is -1, which is out of the 1..255 range, so the run reports the
    // range rather than the parse -- which is the point: it parsed.
    let run = compile_and_run_raw("ERROR NOT 0\n", "").expect("should compile");
    assert!(
        run.stderr.contains("Illegal function call"),
        "NOT 0 should reach the range check, got {:?}",
        run.stderr
    );

    let run = compile_and_run_raw("N = 10\nERROR NOT N\n", "").expect("should compile");
    assert!(
        run.stderr.contains("Illegal function call"),
        "{:?}",
        run.stderr
    );

    let run = compile_and_run_raw("ERROR (5)\n", "").expect("should compile");
    assert!(
        run.stderr.contains("Illegal function call"),
        "{:?}",
        run.stderr
    );
}

/// `ERROR` is still not a value, and `ON ERROR` is still refused.
#[test]
fn test_error_is_a_statement_not_a_name() {
    // It stays in the UNSUPPORTED table for exactly this: recognised as a
    // statement only when an operand follows it, so every other mention still
    // gets a reason rather than becoming a variable that reads as zero.
    for source in ["PRINT ERROR\n", "ERROR\n", "X = ERROR + 1\n"] {
        let err = compile_only(source).expect_err("ERROR is not a value");
        assert!(
            err.contains("not supported"),
            "{source:?} got: {}",
            err.stderr
        );
        assert!(err.is_clean_rejection());
    }
}

/// A line-numbered listing reports its BASIC line number, not the source line.
///
/// These are two different numbering systems and the error path used the wrong
/// one: `current_line` is the lexer's physical line, while the `_line_NNN`
/// labels a program branches to come from `StmtKind::Label(n)`. A listing whose
/// line 110 failed said "in 4", so the number in the message named nothing the
/// programmer could see, and disagreed with LANGREF's own example.
#[test]
fn test_error_reports_the_basic_line_number() {
    let run = compile_and_run_raw(
        "REM a header comment\nREM and another\n100 DIM A(3)\n110 PRINT A(99)\n",
        "",
    )
    .expect("should compile");
    assert!(
        run.stderr.contains("in 110"),
        "expected the BASIC line 110, got {:?}",
        run.stderr
    );
}

/// A program written without line numbers still reports its source line.
///
/// GW-BASIC has nothing else to say here and reports nothing; a source line is
/// what a programmer can act on, and it is the style everything in examples/
/// is written in.
#[test]
fn test_error_reports_the_source_line_without_line_numbers() {
    let run = compile_and_run_raw("DIM A(2)\nPRINT \"x\"\nA(9) = 1\n", "").expect("should compile");
    assert!(
        run.stderr.contains("in 3"),
        "expected the source line 3, got {:?}",
        run.stderr
    );
}

/// A statement ahead of the first line number has no BASIC line to report.
#[test]
fn test_error_before_the_first_line_number() {
    let run = compile_and_run_raw("DIM A(2)\nA(9) = 1\n100 END\n", "").expect("should compile");
    assert!(
        run.stderr.contains("in 2"),
        "nothing numbered has run yet, so the source line stands: {:?}",
        run.stderr
    );
}

/// An error raised inside a runtime helper reports its line, as every other
/// runtime error does: "?File not found in 20", not a bare "?File not found".
///
/// Most file helpers, PRINT USING and VAL are given no line, and passed 0 to
/// `_rt_error`, which then printed the message alone. Generated code now
/// stores the line in `_err_line` before each call that can fail, and the
/// runtime falls back on it when it is given 0.
#[test]
fn test_errors_raised_in_helpers_report_their_line() {
    let cases = [
        (
            "10 PRINT \"x\"\n20 OPEN \"missing.txt\" FOR INPUT AS #1\n",
            "File not found",
        ),
        (
            "10 PRINT \"x\"\n20 OPEN \"no-such-dir/x.txt\" FOR OUTPUT AS #1\n",
            "Path not found",
        ),
        (
            "10 OPEN \"a.txt\" FOR OUTPUT AS #1\n20 OPEN \"b.txt\" FOR OUTPUT AS #1\n",
            "File already open",
        ),
        (
            "10 PRINT \"x\"\n20 OPEN \"\" FOR RANDOM AS #1\n",
            "Bad file name",
        ),
        (
            "5 OPEN \"e.txt\" FOR OUTPUT AS #1\n6 CLOSE #1\n10 OPEN \"e.txt\" FOR INPUT AS #1\n20 INPUT #1, A\n",
            "Input past end of file",
        ),
        (
            "5 OPEN \"e.txt\" FOR OUTPUT AS #1\n6 CLOSE #1\n10 OPEN \"e.txt\" FOR INPUT AS #1\n20 LINE INPUT #1, A$\n",
            "Input past end of file",
        ),
        (
            "10 OPEN \"f.txt\" FOR OUTPUT AS #1\n20 INPUT #1, A$\n",
            "Bad file mode",
        ),
        (
            "5 OPEN \"f.txt\" FOR OUTPUT AS #1\n6 CLOSE #1\n10 OPEN \"f.txt\" FOR INPUT AS #1\n20 PRINT #1, \"x\"\n",
            "Bad file mode",
        ),
        (
            "10 OPEN \"f.txt\" FOR OUTPUT AS #1\n20 FIELD #1, 4 AS A$\n",
            "Bad file mode",
        ),
        ("10 PRINT \"x\"\n20 PRINT #3, \"x\"\n", "Bad file number"),
        (
            "10 OPEN \"r.dat\" FOR RANDOM AS #1 LEN = 4\n20 FIELD #1, 8 AS A$\n",
            "FIELD overflow",
        ),
        (
            "10 PRINT \"x\"\n20 PRINT USING \"##\"; \"abc\"\n",
            "Type mismatch",
        ),
        ("10 PRINT \"x\"\n20 X = VAL(\"1D400\")\n", "Overflow"),
        (
            "10 SUB S\n15 OPEN \"missing.txt\" FOR INPUT AS #1\n16 END SUB\n20 CALL S\n",
            "File not found",
        ),
    ];
    for (source, message) in cases {
        let run = compile_and_run_raw(source, "").expect("should compile");
        assert_eq!(run.exit_code, Some(1), "{source:?}: {}", run.stderr);
        let line = if source.contains("SUB") { 15 } else { 20 };
        assert_eq!(
            run.stderr.trim(),
            format!("?{message} in {line}"),
            "{source:?}"
        );
    }
}

/// `_err_line` is stored once in a statement rather than before every
/// helper, so a FUNCTION called between two helpers -- whose own statements
/// store their lines -- must not leave its line for the second helper's
/// error. Nor may an earlier statement on the same line leave its own.
#[test]
fn test_helper_error_line_after_a_function_call() {
    let cases = [
        "FUNCTION F(X)\n  PRINT \"f\";\n  F = X\nEND FUNCTION\nPRINT USING \"##\"; 1; F(1); \"x\"\n",
        "SUB S\n  PRINT \"s\";\nEND SUB\nPRINT \"a\";\nS: PRINT \"b\";: PRINT USING \"##\"; \"x\"\n",
    ];
    for source in cases {
        let run = compile_and_run_raw(source, "").expect("should compile");
        assert_eq!(run.exit_code, Some(1), "{source:?}: {}", run.stderr);
        assert_eq!(run.stderr.trim(), "?Type mismatch in 5", "{source:?}");
    }
}

/// A program without line numbers reports the source line of a helper's
/// error, as it does for any other.
#[test]
fn test_errors_raised_in_helpers_report_the_source_line() {
    let run = compile_and_run_raw(
        "PRINT \"x\"\nPRINT \"y\"\nOPEN \"missing.txt\" FOR INPUT AS #1\n",
        "",
    )
    .expect("should compile");
    assert_eq!(run.stderr.trim(), "?File not found in 3");
}

/// Runtime diagnostics go to stderr, leaving the program's own output clean.
#[test]
fn test_runtime_errors_go_to_stderr() {
    let run =
        compile_and_run_raw("DIM A(2)\nPRINT \"out\"\nA(9) = 1\n", "").expect("should compile");
    assert_eq!(run.lines(), vec!["out"], "stdout has only program output");
    assert!(run.stderr.contains("Subscript out of range"));
}

/// Correct programs are unaffected by the checks.
#[test]
fn test_checks_do_not_disturb_correct_programs() {
    let run = compile_and_run_raw(
        r#"
DIM A(9)
FOR I = 0 TO 9
A(I) = I * 2
NEXT I
S = 0
FOR I = 0 TO 9
S = S + A(I)
NEXT I
PRINT S
PRINT 10 / 4
PRINT 10 \ 4
PRINT 10 MOD 4
PRINT SQR(16)
PRINT LOG(1)
"#,
        "",
    )
    .expect("should compile");
    assert_eq!(run.lines(), vec!["90", "2.5", "2", "2", "4", "0"]);
    assert_eq!(run.exit_code, Some(0));
}

/// The new statements are checked for misuse.
#[test]
fn test_new_statement_misuse_is_diagnosed() {
    expect_rejected("EXIT FOR\n", "EXIT outside of a FOR loop");
    expect_rejected("EXIT DO\n", "EXIT outside of a DO or WHILE loop");
    expect_rejected("EXIT SUB\n", "EXIT SUB/FUNCTION outside of a procedure");
    expect_rejected(
        "A = 1\nB$ = \"x\"\nSWAP A, B$\n",
        "SWAP requires both values to be the same type",
    );
    expect_rejected("X = 1\nCONST C = X\n", "must have a constant value");
    expect_rejected("PRINT USING 5; 1\n", "PRINT USING needs a string format");
}

/// OPTION BASE placement and value are checked, and subscript 0 becomes out of
/// range once base 1 is in effect.
#[test]
fn test_option_base_rules() {
    expect_rejected("DIM A(3)\nOPTION BASE 1\n", "must come before any DIM");
    expect_rejected("OPTION BASE 1\nOPTION BASE 0\n", "may appear only once");
    expect_rejected("OPTION BASE 2\n", "OPTION BASE takes 0 or 1");
    expect_rejected("DEF ABC(X) = X\n", "must begin with FN");

    let run = compile_and_run_raw("OPTION BASE 1\nDIM A(3)\nPRINT A(0)\n", "").unwrap();
    assert!(run.stderr.contains("Subscript out of range"));
    assert_eq!(run.exit_code, Some(1));
}

/// REDIM must keep the array's rank, with or without PRESERVE.
#[test]
fn test_redim_rules() {
    expect_rejected("DIM A(2,2)\nREDIM A(3)\n", "must keep its 2 dimensions");
    expect_rejected("DIM A(2)\nREDIM A(3, 3)\n", "must keep its 1 dimension");
    expect_rejected(
        "DIM A(2,2)\nREDIM PRESERVE A(3)\n",
        "REDIM PRESERVE of 'A' must keep its 2 dimensions; only the last one's upper bound may change",
    );
}

/// PRESERVE on an array of several dimensions is QuickBASIC's, as long as
/// the rank is unchanged: only the last dimension's upper bound may change,
/// which is checked when the program runs. It was refused outright, with a
/// message -- "may only change its last dimension" -- that said the opposite
/// of what had gone wrong when that was all the program did.
#[test]
fn test_redim_preserve_of_several_dimensions_compiles() {
    for source in [
        "DIM A(2, 3)\nREDIM PRESERVE A(2, 5)\n",
        "DIM A(1 TO 2, 3, 4)\nREDIM PRESERVE A(1 TO 2, 3, 9)\n",
        "REDIM B$(2, 2)\nREDIM PRESERVE B$(2, 4)\n",
    ] {
        if let Err(e) = compile_only(source) {
            panic!("{source:?} should compile, got:\n{}", e.stderr);
        }
    }
}

/// TYPE declarations and uses are checked.
#[test]
fn test_type_rules() {
    expect_rejected(
        "TYPE P\nX AS INTEGER\nEND TYPE\nDIM Q AS P\nPRINT Q.Z\n",
        "TYPE 'P' has no field 'Z'",
    );
    expect_rejected("DIM Q AS NoSuch\n", "undefined TYPE 'NOSUCH'");
    expect_rejected("DIM A(3)\nPRINT A(1).X\n", "is not a record");
    expect_rejected(
        "TYPE P\nX AS INTEGER\nX AS LONG\nEND TYPE\n",
        "is declared twice",
    );
    expect_rejected("TYPE P\nQ AS P\nEND TYPE\n", "cannot contain itself");
    expect_rejected(
        "TYPE P\nX AS INTEGER\nEND TYPE\nTYPE Q\nY AS INTEGER\nEND TYPE\nDIM A AS P\nDIM B AS Q\nA = B\n",
        "can only be assigned another P record",
    );
    // A record-returning FUNCTION would need the caller to provide storage;
    // rejected rather than miscompiled.
    expect_rejected(
        "TYPE P\nX AS INTEGER\nEND TYPE\nFUNCTION Make AS P\nEND FUNCTION\n",
        "cannot return the record type",
    );
}

/// Inputs that used to abort the compiler with a Rust panic instead of a
/// diagnostic. Every rejection here must be clean (exit 1, not 101).
#[test]
fn test_type_confusion_is_diagnosed_not_panicked() {
    expect_rejected("DIM A(3)\nA(0) = \"x\"\n", "cannot assign string value");
    expect_rejected("DIM S$(3)\nS$(0) = 1\n", "cannot assign numeric value");
    expect_rejected(
        "SUB T(N)\nPRINT N\nEND SUB\nT(\"x\")\n",
        "argument 1 of 'T' is numeric, but a string value was given",
    );
    expect_rejected(
        "SUB T(S$)\nPRINT S$\nEND SUB\nT(1)\n",
        "argument 1 of 'T' is string, but a numeric value was given",
    );
    expect_rejected("PRINT SQR(\"x\")\n", "'SQR' takes a numeric argument");
    expect_rejected(
        "OPEN \"f\" FOR OUTPUT AS #\"x\"\n",
        "a file number must be numeric",
    );
    expect_rejected("FOR I$ = 1 TO 3\nNEXT I$\n", "must be numeric");
    expect_rejected("DIM A(3)\nPRINT A(\"x\")\n", "subscript must be numeric");
    expect_rejected("DIM A()\n", "needs at least one dimension");
}

/// A whole record is not a value, though it may be assigned or passed.
#[test]
fn test_whole_record_is_not_a_value() {
    let ty = "TYPE P\nX AS INTEGER\nEND TYPE\nDIM Q AS P\n";
    expect_rejected(&format!("{ty}PRINT Q\n"), "has no value");
    expect_rejected(&format!("{ty}PRINT Q + 1\n"), "has no value");
}

/// An input target is checked the way a value of the same shape would be.
///
/// Nothing checked these at all: `LINE INPUT N` compiled, and since codegen
/// reads a string and stores it as it stands, N was handed a pointer to
/// reinterpret as a double -- it printed 4.3e-315. A whole record, or a field
/// that does not exist, went the same way unnoticed.
#[test]
fn test_input_targets_are_checked() {
    let ty = "TYPE P\nX AS INTEGER\nEND TYPE\nDIM R AS P\n";
    expect_rejected("LINE INPUT N\n", "LINE INPUT needs a string variable");
    expect_rejected(
        "OPEN \"f\" FOR INPUT AS #1\nLINE INPUT #1, N\n",
        "LINE INPUT needs a string variable",
    );
    expect_rejected(&format!("{ty}INPUT R\n"), "has no value");
    expect_rejected(&format!("{ty}READ R\n"), "has no value");
    expect_rejected(&format!("{ty}INPUT R.NOSUCH\n"), "has no field 'NOSUCH'");
}

/// ...and the forms that were always legal still are.
#[test]
fn test_valid_input_targets_still_compile() {
    let ty = "TYPE P\nX AS INTEGER\nEND TYPE\nDIM R AS P\n";
    for source in [
        "LINE INPUT S$\n",
        "INPUT N\n",
        "INPUT A$, B\n",
        "DIM A(3)\nINPUT A(1)\n",
        &format!("{ty}INPUT R.X\n"),
        &format!("{ty}DATA 1\nREAD R.X\n"),
    ] {
        compile_only(source).unwrap_or_else(|e| panic!("{source:?} should compile:\n{}", e.stderr));
    }
}

/// A file number outside 1-15 is refused rather than indexing off the table.
///
/// The runtime's handle table is 16 slots; nothing checked the index, so
/// `AS #900000` wrote a FILE* far outside it and the program died with a
/// segfault instead of a diagnostic. Slot 0 is stdout, so it is not a
/// program's to open either.
#[test]
fn test_file_number_out_of_range() {
    expect_rejected("OPEN \"a\" FOR OUTPUT AS #0\n", "file number");
    expect_rejected("OPEN \"a\" FOR OUTPUT AS #16\n", "file number");
    expect_rejected("CLOSE #99\n", "file number");
    expect_rejected("PRINT EOF(0)\n", "file number");
}

/// The same check at run time, when the number is not a constant.
#[test]
fn test_file_number_out_of_range_at_runtime() {
    for source in [
        "PRINT \"before\"\nN = 900000\nCLOSE #N\n",
        "PRINT \"before\"\nN = 900000\nPRINT EOF(N)\n",
        "PRINT \"before\"\nN = 900000\nPRINT LOF(N)\n",
        "PRINT \"before\"\nN = 0\nOPEN \"a\" FOR OUTPUT AS #N\n",
    ] {
        let run = compile_and_run_raw(source, "").unwrap();
        assert!(
            run.stderr.contains("Bad file number"),
            "expected a diagnostic for {:?}, got {:?} / {:?}",
            source,
            run.stdout,
            run.stderr
        );
        assert_eq!(run.exit_code, Some(1), "for {:?}", source);
    }
}

/// ...including on the way to a file.
///
/// Sema's `PrintFile` arm is a copy of the `Print` one that never called
/// `reject_record_value`, so `PRINT #1, Q` compiled and wrote garbage while
/// `PRINT Q` was correctly refused.
#[test]
fn test_whole_record_is_not_a_value_to_a_file() {
    let ty = "TYPE P\nX AS INTEGER\nEND TYPE\nDIM Q AS P\n";
    expect_rejected(
        &format!("{ty}OPEN \"r.txt\" FOR OUTPUT AS #1\nPRINT #1, Q\n"),
        "has no value",
    );
}

/// A DIM that runs twice is "Duplicate definition" (10); it used to clear and
/// reallocate the array silently. After ERASE the array may be DIMmed again,
/// and REDIM may always resize it.
#[test]
fn test_dim_twice_is_a_duplicate_definition() {
    let run = compile_and_run_raw("FOR I = 1 TO 2\nDIM A(3)\nA(1) = I\nNEXT I\n", "")
        .expect("should compile");
    assert!(
        run.stderr.contains("Duplicate definition in 2"),
        "{}",
        run.stderr
    );
    let run = compile_and_run_raw(
        "DIM A(3)\nA(1) = 5\nERASE A\nDIM A(4)\nPRINT A(1); UBOUND(A)\nREDIM A(9)\nPRINT UBOUND(A)\nERROR 10\n",
        "",
    )
    .unwrap();
    assert_eq!(run.lines(), vec!["0  4", "9"]);
    assert!(
        run.stderr.contains("Duplicate definition"),
        "{}",
        run.stderr
    );
}

/// Anything that is not a record lvalue must be rejected where a record
/// parameter is expected, rather than crashing at run time.
#[test]
fn test_record_parameter_rejects_non_records() {
    let header = "TYPE P\nX AS INTEGER\nEND TYPE\nSUB Show(V AS P)\nPRINT V.X\nEND SUB\n";

    for arg in ["1", "N", "\"s\""] {
        let source = format!("{header}Show {arg}\n");
        let err = compile_only(&source).expect_err("should be rejected");
        assert!(err.is_clean_rejection(), "{}", err.stderr);
        assert!(
            err.stderr.contains("must be TYPE P"),
            "wrong message for {arg}: {}",
            err.stderr
        );
    }
}

/// A record of the wrong type names both types in the diagnostic.
#[test]
fn test_record_parameter_rejects_wrong_type() {
    let err = compile_only(
        "TYPE P\nX AS INTEGER\nEND TYPE\nTYPE R\nY AS INTEGER\nEND TYPE\nSUB Show(V AS P)\nPRINT V.X\nEND SUB\nDIM W AS R\nShow W\n",
    )
    .expect_err("should be rejected");
    assert!(err.is_clean_rejection(), "{}", err.stderr);
    assert!(
        err.stderr
            .contains("is TYPE P, but a TYPE R value was given"),
        "{}",
        err.stderr
    );
}

/// A declared result type that contradicts the name's suffix is ambiguous.
#[test]
fn test_function_type_conflicts_with_suffix() {
    let err = compile_only("FUNCTION M$(X) AS INTEGER\nM$ = \"a\"\nEND FUNCTION\nPRINT M$(1)\n")
        .expect_err("should be rejected");
    assert!(err.is_clean_rejection(), "{}", err.stderr);
    assert!(err.stderr.contains("suffix"), "{}", err.stderr);
}

/// A SUB has no result, so an AS clause on one describes nothing.
#[test]
fn test_sub_cannot_be_declared_as_a_type() {
    let err = compile_only("SUB T(X) AS INTEGER\nPRINT X\nEND SUB\nT 1\n")
        .expect_err("should be rejected");
    assert!(err.is_clean_rejection(), "{}", err.stderr);
    assert!(err.stderr.contains("no return value"), "{}", err.stderr);
}

/// A dimension the array does not have is an error, not a read past the
/// descriptor.
#[test]
fn test_bounds_dimension_out_of_range() {
    let err = compile_only("DIM A(4)\nPRINT UBOUND(A, 3)\n").expect_err("should be rejected");
    assert!(err.is_clean_rejection(), "{}", err.stderr);
    assert!(
        err.stderr.contains("dimension 3 does not exist"),
        "{}",
        err.stderr
    );
}

/// The same check at run time, when the dimension is computed.
#[test]
fn test_bounds_computed_dimension_out_of_range() {
    let run = compile_and_run_raw("DIM A(4)\nK = 3\nPRINT UBOUND(A, K)\n", "").unwrap();
    assert_eq!(run.exit_code, Some(1));
    assert!(
        run.stderr.contains("Subscript out of range"),
        "{}",
        run.stderr
    );
}

/// LBOUND/UBOUND need an array, and a dimension that is a number.
#[test]
fn test_bounds_argument_diagnostics() {
    let err = compile_only("PRINT UBOUND(Z)\n").expect_err("should be rejected");
    assert!(
        err.stderr.contains("not a declared array"),
        "{}",
        err.stderr
    );

    let err = compile_only("DIM A(4)\nPRINT UBOUND(A, \"x\")\n").expect_err("should be rejected");
    assert!(err.stderr.contains("must be numeric"), "{}", err.stderr);
}

/// LET still needs an assignment, not a bare call.
#[test]
fn test_let_requires_an_assignment() {
    let err = compile_only("SUB T\nPRINT 1\nEND SUB\nLET T\n").expect_err("should be rejected");
    assert!(err.is_clean_rejection(), "{}", err.stderr);
    assert!(
        err.stderr.contains("LET needs an assignment"),
        "{}",
        err.stderr
    );
}

/// Exhausting the GOSUB return stack must abort cleanly.
///
/// This is the one runtime helper no test reached: the GOSUB stack holds 64K
/// entries, so nothing short of unbounded recursion touches it. It is also the
/// path whose message length was once hand-counted wrong, and the last
/// diagnostic that went to stdout instead of stderr.
#[test]
fn test_gosub_stack_overflow() {
    let run = compile_and_run_raw("PRINT \"before\"\n100 GOSUB 100\nRETURN\n", "").unwrap();
    assert_eq!(run.exit_code, Some(1));
    // Output produced before the abort survives, and the diagnostic does not
    // pollute it.
    assert_eq!(run.stdout.trim(), "before");
    assert!(
        run.stderr.contains("GOSUB stack overflow"),
        "stderr was {:?}",
        run.stderr
    );
}

/// A RETURN reached with nothing on the GOSUB stack is GW-BASIC's error 3.
///
/// Sema refuses a program with no GOSUB at all, but falling into a subroutine
/// is the classic way to reach one at run time, and it used to pop past the
/// top of the stack and jump to whatever was there.
#[test]
fn test_return_without_gosub_at_run_time() {
    let src = "10 PRINT \"A\"\n20 GOSUB 100\n30 PRINT \"B\"\n100 PRINT \"SUB\"\n110 RETURN\n";
    let run = compile_and_run_raw(src, "").unwrap();
    assert_eq!(run.lines(), &["A", "SUB", "B", "SUB"]);
    assert!(
        run.stderr.contains("RETURN without GOSUB"),
        "stderr was {:?}",
        run.stderr
    );
    assert_eq!(run.exit_code, Some(1));
}

/// ...and it is trappable, as error number 3.
#[test]
fn test_return_without_gosub_is_trappable() {
    let src = "10 ON ERROR GOTO 200\n20 GOSUB 100\n30 PRINT \"B\"\n\
               100 PRINT \"SUB\"\n110 RETURN\n200 PRINT \"ERR\"; ERR\n210 END\n";
    let out = compile_and_run(src).unwrap();
    assert_eq!(crate::common::lines(&out), &["SUB", "B", "SUB", "ERR 3"]);
}

/// A procedure's RETURN may only go back to a GOSUB made in that procedure.
///
/// Popping a return site that main pushed would jump into main's code with the
/// procedure's frame still live.
#[test]
fn test_return_cannot_cross_into_another_scope() {
    let src = "10 GOSUB 100\n20 PRINT \"never\"\n30 END\n100 CALL S\n110 RETURN\n\
               SUB S\n  IF 0 THEN GOSUB 500\n500 PRINT \"in S\"\n  RETURN\nEND SUB\n";
    let run = compile_and_run_raw(src, "").unwrap();
    assert_eq!(run.lines(), &["in S"]);
    assert!(
        run.stderr.contains("RETURN without GOSUB"),
        "stderr was {:?}",
        run.stderr
    );
    assert_eq!(run.exit_code, Some(1));
}

/// `ERROR 3` raises the same error by number.
#[test]
fn test_error_3_is_return_without_gosub() {
    let run = compile_and_run_raw("ERROR 3\n", "").unwrap();
    assert!(
        run.stderr.contains("RETURN without GOSUB"),
        "stderr was {:?}",
        run.stderr
    );
    assert_eq!(run.exit_code, Some(1));
}

/// `--unsafe` removes the runtime checks, and the program still works.
///
/// The flag's entire effect is on emitted code, so without a test that runs
/// something built with it, it could stop working -- or stop removing anything
/// -- and nothing would notice.
#[test]
fn test_unsafe_flag_still_produces_correct_programs() {
    let source = "DIM A(5)\nFOR I = 0 TO 5\nA(I) = I * I\nNEXT I\nPRINT A(3); A(5)\nPRINT 7 \\ 2\n";

    let checked = compile_and_run_raw(source, "").unwrap();
    let unchecked = compile_and_run_flags(source, "", &["--unsafe"]).unwrap();

    let expected: Vec<&str> = vec!["9  25", "3"];
    assert_eq!(checked.lines(), expected);
    assert_eq!(
        unchecked.stdout.trim(),
        checked.stdout.trim(),
        "--unsafe must not change a correct program's output"
    );
    assert_eq!(unchecked.exit_code, Some(0));
}

/// A bounds violation is caught with checks on, and is not with `--unsafe`.
#[test]
fn test_unsafe_flag_removes_the_bounds_check() {
    let source = "DIM A(2)\nPRINT \"start\"\nA(99) = 1\nPRINT \"end\"\n";

    let checked = compile_and_run_raw(source, "").unwrap();
    assert_eq!(checked.exit_code, Some(1));
    assert!(checked.stderr.contains("Subscript out of range"));

    // Without the check the write goes through; the program is in undefined
    // behaviour, so only the absence of the diagnostic is assertable.
    let unchecked = compile_and_run_flags(source, "", &["--unsafe"]).unwrap();
    assert!(
        !unchecked.stderr.contains("Subscript out of range"),
        "--unsafe still emitted the check: {:?}",
        unchecked.stderr
    );
}

/// A built-in that takes no argument cannot double as a variable name.
///
/// A bare `TIMER` is a call, so allowing `TIMER = 5` would make the write and
/// the read refer to different things.
#[test]
fn test_zero_arg_builtins_are_not_assignable() {
    for name in ["TIMER", "RND"] {
        let err =
            compile_only(&format!("{name} = 5\nPRINT {name}\n")).expect_err("should be rejected");
        assert!(err.is_clean_rejection(), "{}", err.stderr);
        assert!(
            err.stderr.contains("cannot be assigned to"),
            "{name}: {}",
            err.stderr
        );
    }
}

// ---------------------------------------------------------------------------
// Unimplemented GW-BASIC names
//
// These matter more than a typo diagnostic does. An unrecognised name is
// ordinarily just a new variable, so before the compiler knew these words,
// `PRINT DATE$` printed an empty string and `ON ERROR GOTO 100` compiled into
// a computed GOTO on a variable that is always zero -- falling straight
// through the error handler a program was relying on. A GW-BASIC listing
// compiled clean and then quietly did the wrong thing.

/// The whole point: every one of these is refused rather than silently read as
/// an empty variable.
#[test]
fn test_unimplemented_gwbasic_names_are_diagnosed() {
    let cases = [
        ("A$ = INKEY$\n", "INKEY$"),
        ("PRINT CSRLIN\n", "CSRLIN"),
        ("A$ = INPUT$(3)\n", "INPUT$"),
        ("PRINT PEEK(0)\n", "PEEK"),
        ("POKE 0, 1\n", "POKE"),
        ("SCREEN 13\n", "SCREEN"),
        ("PLAY \"cde\"\n", "PLAY"),
        ("LPRINT \"x\"\n", "LPRINT"),
        ("CHAIN \"other\"\n", "CHAIN"),
        ("X = ERDEV\n", "ERDEV"),
        ("A$ = IOCTL$(1)\n", "IOCTL$"),
        ("MOTOR 1\n", "MOTOR"),
        ("PCOPY 0, 1\n", "PCOPY"),
        ("ON TIMER(5) GOSUB 10\n10 RETURN\n", "ON TIMER"),
        ("ON COM(1) GOSUB 10\n10 RETURN\n", "ON COM"),
        ("ON PLAY(3) GOSUB 10\n10 RETURN\n", "ON PLAY"),
        ("TIMER ON\n", "TIMER ON"),
        ("TIMER OFF\n", "TIMER OFF"),
        ("LINE (0, 0)-(10, 10)\n", "LINE"),
        ("DEF SEG = 0\n", "DEF SEG"),
    ];

    for (source, name) in cases {
        let err = compile_only(source)
            .expect_err(&format!("{} must be refused, not silently accepted", name));
        assert!(
            err.contains("not supported") || err.contains("is not supported yet"),
            "{} was refused, but without saying why: {}",
            name,
            err.stderr
        );
        assert!(
            err.is_clean_rejection(),
            "{} should be diagnosed, not panic on: {}",
            name,
            err.stderr
        );
    }
}

/// `ON ERROR GOTO` still cannot fall through silently.
///
/// It once parsed as a computed GOTO on a variable named ERROR, which is
/// always zero, so the handler never ran and nothing said so. It is a real
/// statement now, and the property that mattered is unchanged: a handler
/// naming a line the program does not have is refused, not ignored.
#[test]
fn test_on_error_goto_a_missing_line_is_refused() {
    let err = compile_only("ON ERROR GOTO 100\nPRINT \"x\"\nEND\n")
        .expect_err("a handler must name a line that exists");
    assert!(
        err.contains("ON ERROR GOTO"),
        "expected the statement named, got: {}",
        err.stderr
    );
    assert!(err.is_clean_rejection());
}

/// Assigning to one of these names is a GW-BASIC statement, not the creation
/// of a variable that happens to be called TIME$ or INKEY$.
#[test]
fn test_assignment_to_an_unimplemented_name_is_refused() {
    // Still unimplemented: the refusal explains itself.
    let err = compile_only("INKEY$ = \"x\"\n").expect_err("INKEY$ = ... must be refused");
    assert!(err.contains("not supported"), "got: {}", err.stderr);

    // Implemented as a function: GW-BASIC's `DATE$ = ...` sets the system
    // clock, which this does not do, so it is refused for a different reason.
    let err = compile_only("DATE$ = \"01-01-2026\"\n").expect_err("DATE$ = ... must be refused");
    assert!(err.contains("built-in function"), "got: {}", err.stderr);
}

/// The diagnostic says why, and distinguishes "not yet" from "not ever".
#[test]
fn test_unsupported_diagnostics_explain_themselves() {
    let err = compile_only("PRINT PEEK(0)\n").expect_err("PEEK must be refused");
    assert!(
        err.contains("direct memory access"),
        "a permanent non-goal should say so: {}",
        err.stderr
    );

    let err = compile_only("PRINT INKEY$\n").expect_err("INKEY$ must be refused");
    assert!(
        err.contains("not implemented yet"),
        "a planned feature should say so: {}",
        err.stderr
    );

    // Sound was once refused as "not supported", which read as a decision
    // rather than a queue position. These are deferred, not declined.
    for source in ["SOUND 440, 5\n", "PLAY \"cde\"\n", "LPRINT \"x\"\n"] {
        let err = compile_only(source).expect_err("must still be refused");
        assert!(
            err.contains("not implemented yet"),
            "a deferred feature should say so: {}",
            err.stderr
        );
    }
}

/// A `DEF*` default must not rename a name the compiler refuses.
///
/// `apply_default_types` rewrites every unsuffixed name a `DEF*` range covers,
/// and `unsupported_reason` matches the unsuffixed spelling -- so under
/// `DEFINT A-Z` the table was consulted for `ERROR%` and missed. That is not a
/// cosmetic gap: `ON ERROR GOTO 100` went back to compiling as a computed GOTO
/// on a variable that is always zero, which is the precise silent
/// fall-through the table was written to prevent, restored by a feature added
/// four commits later.
#[test]
fn test_a_def_type_does_not_defeat_the_refusals() {
    // Every shape the refusal is reached through: a bare name in an
    // expression, a statement-position call, and the ON ERROR special case.
    let cases = [
        ("DEFINT A-Z\nPRINT ERROR\n", "ERROR"),
        ("DEFINT A-Z\nPRINT CSRLIN\n", "CSRLIN"),
        ("DEFSTR A-Z\nPRINT INKEY$\n", "INKEY$"),
        ("DEFLNG A-Z\nPRINT CSRLIN\n", "CSRLIN"),
    ];

    for (source, name) in cases {
        let err = compile_only(source)
            .expect_err(&format!("{} must stay refused under a DEF* default", name));
        assert!(
            err.contains("not supported"),
            "{name} was accepted under a DEF* default: {}",
            err.stderr
        );
        assert!(err.is_clean_rejection());
    }
}

/// `NAME` was documented as unimplemented but missing from the table, so it
/// fell through to "unknown subroutine" -- the generic message the table exists
/// to replace. Nothing else distinguishes a name this compiler knows about and
/// has not written from one the program simply misspelled.
#[test]
fn test_documented_unimplemented_names_are_all_in_the_table() {
    for source in [
        "FILES\n",
        "LPRINT \"a\"\n",
        "X$ = INKEY$\n",
        "X$ = INPUT$(1)\n",
    ] {
        let err = compile_only(source).expect_err("must be refused");
        assert!(
            err.contains("not implemented yet"),
            "expected the table's message, got: {}",
            err.stderr
        );
        assert!(
            !err.contains("unknown subroutine"),
            "fell through to the generic message: {}",
            err.stderr
        );
    }
}

/// Every GW-BASIC name the compiler does not provide is refused with its
/// reason, whatever shape the statement takes.
///
/// Two gaps. Some names were missing from the table: `EXTERR(0)` compiled as
/// an array nobody declared and read 0, and ENVIRON, LCOPY and DELETE fell
/// through to "unknown subroutine". Others were in it, but their statement
/// form -- `NAME a AS b`, `CIRCLE (x,y), r`, `KEY(1) ON` -- is not the shape of
/// a call, so the parser failed on the AS, the comma or the ON before sema
/// could give the reason, and the program was told only "unexpected AS".
#[test]
fn test_unsupported_statements_are_refused_with_their_reason() {
    let cases = [
        ("X = EXTERR(0): PRINT X\n", "MS-DOS"),
        ("X$ = MKSMBF$(1.0)\n", "Microsoft Binary Format"),
        ("X = FILEATTR(1, 1)\n", "not implemented yet"),
        ("LCOPY\n", "printer"),
        ("LLIST\n", "interpreter command"),
        ("DELETE 10\n", "interpreter command"),
        ("DELETE 10-20\n", "interpreter command"),
        ("CIRCLE (5,5), 3\n", "graphics is not supported"),
        ("VIEW (0,0)-(10,10)\n", "console windowing"),
        ("WINDOW (0,0)-(1,1)\n", "graphics is not supported"),
        ("VIEW PRINT 1 TO 10\n", "console windowing"),
        ("KEY(1) ON\n", "KEY is not implemented yet"),
        ("COM(1) ON\n", "serial-port event trapping"),
        ("PEN ON\n", "light-pen input"),
        ("STRIG ON\n", "joystick input"),
        ("PLAY ON\n", "PLAY is not implemented yet"),
        // Inside a block and a single-line IF, the refusal costs only the
        // statement: the END IF and the rest of the program still parse.
        ("IF 1 THEN\nPEN ON\nEND IF\nPRINT 1\n", "light-pen input"),
        ("IF 1 THEN KEY(1) ON\n", "KEY is not implemented yet"),
    ];
    for (source, reason) in cases {
        let err = compile_only(source).expect_err(&format!("{source:?} must be refused"));
        assert!(
            err.contains("is not supported") && err.contains(reason),
            "{source:?} should be refused with its reason ({reason:?}), got:\n{}",
            err.stderr
        );
        assert!(
            !err.contains("unexpected") && !err.contains("unknown subroutine"),
            "{source:?} fell through to a generic message:\n{}",
            err.stderr
        );
        assert!(err.is_clean_rejection());
    }
}

/// Refusing an unsupported statement at its first word must not take the
/// name away where a program may still use it: as a label, or as the name of
/// its own SUB.
#[test]
fn test_unsupported_names_still_work_as_labels_and_procedures() {
    let out = compile_and_run("GOTO NAME\nPRINT \"skipped\"\nNAME: PRINT \"label\"\n").unwrap();
    assert_eq!(crate::common::lines(&out), &["label"]);

    let out = compile_and_run("SUB PEN (X)\nPRINT X\nEND SUB\nPEN 5\nCALL PEN(6)\n").unwrap();
    assert_eq!(crate::common::lines(&out), &["5", "6"]);
}

/// A name cannot be both an array and a procedure, or an array and a builtin.
///
/// `A(1)` has to resolve to one thing. Sema resolved such a clash in favour of
/// the array and codegen in favour of the procedure, and the parser's DIM-order
/// heuristic hid the disagreement for as long as it lasted -- both of these
/// compiled silently. Nobody writes this on purpose, and either resolution
/// surprises somebody, so the program is refused instead.
#[test]
fn test_array_and_procedure_name_collisions_are_diagnosed() {
    expect_rejected(
        "DIM F(5)\nF(1) = 7\nFUNCTION F(X)\nF = X * 2\nEND FUNCTION\n",
        "declared both as an array and as a FUNCTION",
    );
    expect_rejected(
        "DIM S(5)\nSUB S(X)\nPRINT X\nEND SUB\n",
        "declared both as an array and as a SUB",
    );
    expect_rejected(
        "DIM LEN(5)\nLEN(1) = 7\n",
        "'LEN' is the name of a built-in function",
    );
}

/// Every syntax error in a program is reported, not just the first.
///
/// Sema has always returned a Vec<Diagnostic>, so five undefined names cost one
/// compile. The parser stopped at the first error, so five typos cost five.
#[test]
fn test_parser_reports_every_error() {
    let e = compile_only("X = )\nGOTO +\nY = *\nPRINT \"ok\"\n")
        .expect_err("three bad statements must be refused");
    for expected in [
        "unexpected ) in an expression",
        "expected a line number or label, got +",
        "unexpected * in an expression",
    ] {
        assert!(
            e.contains(expected),
            "expected {expected:?} among the diagnostics: {}",
            e.stderr
        );
    }
    assert!(
        e.contains("3 errors"),
        "the tally should say 3: {}",
        e.stderr
    );
}

/// One error is "1 error", not "1 errors".
#[test]
fn test_single_error_tally_is_singular() {
    let e = compile_only("X = )\n").expect_err("must be refused");
    assert!(e.contains("1 error\n") || e.stderr.trim_end().ends_with("1 error"));
}

/// Recovery happens inside blocks too, so one bad statement costs that
/// statement and not the block around it.
///
/// Recovering only at the top level would let the error escape the SUB, strand
/// its END SUB, and produce a cascade of complaints about a SUB that was
/// perfectly well closed.
#[test]
fn test_recovery_inside_a_block_does_not_cascade() {
    let e = compile_only("SUB Foo\nX = )\nPRINT 1\nEND SUB\nPRINT 2\n")
        .expect_err("the bad statement must be refused");
    assert!(
        e.contains("1 error"),
        "only the bad statement should be reported: {}",
        e.stderr
    );
    assert!(
        !e.contains("without matching") && !e.contains("missing its"),
        "the SUB was closed correctly and must not be blamed: {}",
        e.stderr
    );
}

/// Errors found before a block that never closes are kept, not discarded.
#[test]
fn test_hard_error_keeps_the_errors_found_before_it() {
    let e = compile_only("X = )\nFOR I = 1 TO 10\nPRINT I\n")
        .expect_err("an unclosed FOR must be refused");
    assert!(
        e.contains("unexpected ) in an expression"),
        "the earlier error must survive: {}",
        e.stderr
    );
    assert!(
        e.contains("FOR is missing its NEXT"),
        "the unclosed block must be reported: {}",
        e.stderr
    );
}

/// Diagnostics quote BASIC, not Rust.
///
/// Errors fell back to `{:?}` on the token, so they showed the lexer's variant
/// names: "Expected To, got Integer(2)" for a missing TO, and `EndSelect`,
/// `LParen` and `Ne` at programmers who had written `END SELECT`, `(` and `<>`.
/// Every fixed token now carries the spelling it was written with.
#[test]
fn test_diagnostics_quote_source_spelling() {
    let cases = [
        ("FOR I = 1 2 3\nNEXT\n", "expected TO, got 2"),
        ("IF THEN\n", "unexpected THEN in an expression"),
        ("GOTO +\n", "expected a line number or label, got +"),
        ("X = )\n", "unexpected ) in an expression"),
        (
            "OPEN \"f\" FOR BOGUS AS #1\n",
            "expected INPUT, OUTPUT, APPEND, RANDOM or BINARY, got identifier 'BOGUS'",
        ),
    ];
    for (source, expected) in cases {
        expect_rejected(source, expected);
    }
}

/// No diagnostic may leak a Rust variant name.
///
/// A cheap guard over the whole set: these are the spellings `{:?}` produced,
/// and none of them is a thing anyone can type in BASIC.
#[test]
fn test_diagnostics_never_show_rust_variant_names() {
    let sources = [
        "FOR I = 1 2 3\nNEXT\n",
        "X = )\n",
        "IF THEN\n",
        "GOTO +\n",
        "X = 1 <> \n",
        "SELECT CASE\n",
    ];
    for source in sources {
        let Err(e) = compile_only(source) else {
            continue;
        };
        for leaked in [
            "EndSelect",
            "LParen",
            "RParen",
            "Integer(",
            "Ident(",
            "Newline",
            "ElseIf",
        ] {
            assert!(
                !e.stderr.contains(leaked),
                "{source:?} leaked the Rust name {leaked:?}: {}",
                e.stderr
            );
        }
    }
}

/// An unclosed block names the construct and the line that opened it.
///
/// None of the seven hand-written body loops checked for end of file. They
/// stopped only because an unrecognised token became "Unexpected token: Eof",
/// so every one of these reported that against the last line of the file and
/// named nothing at all -- the reader was told where the parser gave up rather
/// than where the mistake was.
#[test]
fn test_unclosed_blocks_name_their_opener() {
    let cases = [
        (
            "PRINT 1\nFOR I = 1 TO 10\nPRINT I\n",
            "FOR is missing its NEXT",
        ),
        (
            "PRINT 1\nSUB Foo\nPRINT 1\n",
            "SUB 'FOO' is missing its END SUB",
        ),
        (
            "FUNCTION Bar(X)\nBar = X\n",
            "FUNCTION 'BAR' is missing its END FUNCTION",
        ),
        ("WHILE X < 3\nX = X + 1\n", "WHILE is missing its WEND"),
        ("DO\nX = X + 1\n", "DO is missing its LOOP"),
        ("IF X = 1 THEN\nPRINT 1\n", "IF is missing its END IF"),
        (
            "SELECT CASE X\nCASE 1\nPRINT 1\n",
            "SELECT CASE is missing its END SELECT",
        ),
    ];
    for (source, expected) in cases {
        expect_rejected(source, expected);
    }
}

/// The opener's line is the one reported, not end of file.
#[test]
fn test_unclosed_block_reports_the_opening_line() {
    let e = compile_only("PRINT 1\nPRINT 2\nFOR I = 1 TO 10\nPRINT I\nPRINT I\n")
        .expect_err("an unclosed FOR must be refused");
    assert!(
        e.contains(":3: error:"),
        "should blame the FOR on line 3, not end of file: {}",
        e.stderr
    );
}

/// A block closed by the wrong terminator says which one it wanted.
#[test]
fn test_mismatched_block_terminator_names_both() {
    expect_rejected(
        "FOR I = 1 TO 3\nPRINT I\nWEND\n",
        "FOR needs NEXT to close it, but WEND came first",
    );
    expect_rejected(
        "WHILE X < 3\nX = X + 1\nNEXT\n",
        "WHILE needs WEND to close it, but NEXT came first",
    );
    expect_rejected(
        "DO\nX = X + 1\nEND SUB\n",
        "DO needs LOOP to close it, but END SUB came first",
    );
}

/// Pathological nesting is diagnosed, not fatal.
///
/// The expression parser recursed without a bound, so 50,000 nested parens --
/// or 50,000 unary minuses, which descend through the same path -- aborted the
/// process with "fatal runtime error: stack overflow" and exit code 134. A
/// compiler may refuse its input; it may not die on it, and 134 is outside the
/// contract `is_clean_rejection` describes.
#[test]
fn test_deeply_nested_expressions_are_diagnosed_not_fatal() {
    let n = 50_000;
    expect_rejected(
        &format!("X = {}1{}\n", "(".repeat(n), ")".repeat(n)),
        "nesting is too deep",
    );
    expect_rejected(&format!("X = {}1\n", "-".repeat(n)), "nesting is too deep");
    expect_rejected(
        &format!("X = {}1\n", "NOT ".repeat(n)),
        "nesting is too deep",
    );
}

/// Deeply nested blocks descend through the same statement path.
#[test]
fn test_deeply_nested_blocks_are_diagnosed_not_fatal() {
    let n = 50_000;
    let source = format!(
        "{}PRINT 1\n{}",
        "IF 1 = 1 THEN\n".repeat(n),
        "END IF\n".repeat(n)
    );
    expect_rejected(&source, "nesting is too deep");
}

/// A long run of statement separators must not consume stack either.
///
/// `parse_statement_kind` recursed once per separator to skip it. That is a
/// tail call, so a release build optimized it away and only a debug build
/// overflowed on 200,000 colons -- which is the worst way to hold a bug, since
/// CI runs `cargo test --release`. Skipping them in a loop costs no stack in
/// any profile. A separator run is legal, so this is accepted, not diagnosed.
#[test]
fn test_a_long_run_of_separators_costs_no_stack() {
    let source = format!("X = 1 {}\nPRINT X\n", ":".repeat(200_000));
    let run = compile_and_run(&source).expect("a run of separators is legal, if pointless");
    assert_eq!(run.trim(), "1");
}

/// A line number too large to represent is an error, not a silent zero.
///
/// The lexer parsed it with `unwrap_or(0)`, so `99999999999 PRINT "hi"`
/// compiled as a definition of label 0 -- and any GOTO written to reach it
/// failed separately, because past LONG range the same digits lex as a Double.
/// Every other numeric form in the lexer already refuses to guess.
#[test]
fn test_line_number_out_of_range_is_diagnosed() {
    expect_rejected("99999999999 PRINT \"hi\"\n", "line number");
    // The largest representable one still works.
    compile_only("4294967295 PRINT \"ok\"\n").expect("u32::MAX is a valid line number");
}

/// A DO loop tests its condition at one end or the other, never both.
///
/// The two conditions used to be merged with `condition.or(end_condition)`, so
/// the one on the LOOP was silently discarded: the loop below ran three times
/// and printed 3, with `UNTIL I > 100` having no effect whatever. Writing both
/// is a mistake about which test is being applied, and saying so beats picking
/// one.
#[test]
fn test_do_loop_rejects_a_condition_at_both_ends() {
    expect_rejected(
        "I = 0\nDO WHILE I < 3\nI = I + 1\nLOOP UNTIL I > 100\n",
        "only one end",
    );
    expect_rejected(
        "I = 0\nDO UNTIL I > 3\nI = I + 1\nLOOP WHILE I < 100\n",
        "only one end",
    );
}

/// Each single-ended form still compiles, so the check above is not simply
/// rejecting every DO loop.
#[test]
fn test_do_loop_single_condition_forms_still_compile() {
    for source in [
        "I = 0\nDO WHILE I < 3\nI = I + 1\nLOOP\n",
        "I = 0\nDO UNTIL I > 3\nI = I + 1\nLOOP\n",
        "I = 0\nDO\nI = I + 1\nLOOP WHILE I < 3\n",
        "I = 0\nDO\nI = I + 1\nLOOP UNTIL I > 3\n",
        "I = 0\nDO\nI = I + 1\nIF I > 3 THEN EXIT DO\nLOOP\n",
    ] {
        compile_only(source).unwrap_or_else(|e| {
            panic!("{:?} should compile, but: {}", source, e.stderr);
        });
    }
}

/// The random-access statement names are recognised only in statement
/// position, so a program may still use them for its own variables and
/// procedures -- which GW-BASIC would not allow, but costs nothing to keep.
#[test]
fn test_random_access_keywords_are_not_reserved() {
    for source in [
        "GET = 5\nPRINT GET\n",
        "PUT = 5\nPRINT PUT\n",
        "FIELD = 5\nPRINT FIELD\n",
        "LSET = 5\nPRINT LSET\n",
        "RANDOM = 5\nPRINT RANDOM\n",
        "PRINT LEN(\"abc\")\n",
    ] {
        compile_only(source).unwrap_or_else(|e| {
            panic!("{:?} should still compile, but: {}", source, e.stderr);
        });
    }
}

/// The front end must never panic, whatever it is fed.
///
/// A compiler may reject its input; it may not die on it. The stack overflow on
/// deeply nested expressions was exactly this class of bug and survived 314
/// tests, because every one of them fed the compiler a program someone had
/// thought about. This feeds it token soup instead: every result is acceptable
/// except a panic or an abort, which `is_clean_rejection` distinguishes by exit
/// code (1 = diagnosed, 101 = Rust panic, 134 = abort).
#[test]
fn test_front_end_never_panics_on_token_soup() {
    // Deterministic, so a failure is reproducible from the seed alone.
    let pieces = [
        "PRINT",
        "IF",
        "THEN",
        "ELSE",
        "END",
        "SUB",
        "FUNCTION",
        "FOR",
        "NEXT",
        "WHILE",
        "WEND",
        "DO",
        "LOOP",
        "UNTIL",
        "SELECT",
        "CASE",
        "DIM",
        "TYPE",
        "AS",
        "GOTO",
        "GOSUB",
        "RETURN",
        "MID$",
        "LEN",
        "(",
        ")",
        ",",
        ";",
        ":",
        "#",
        ".",
        "=",
        "<>",
        "+",
        "-",
        "*",
        "/",
        "^",
        "\"s\"",
        "1",
        "1.5",
        "&HFF",
        "A",
        "B$",
        "C%",
        "\n",
        "REM x",
        "'c",
        "LINE INPUT",
        "SWAP",
        "CONST",
        "EXIT",
        "OPTION",
        "BASE",
        "REDIM",
        "PRESERVE",
        "DATA",
        "READ",
        "RESTORE",
        "OPEN",
        "FIELD",
        "LSET",
        "GET",
        "PUT",
        "LOCK",
        "STEP",
        "TO",
        "NOT",
        "AND",
        "OR",
        "XOR",
        "MOD",
    ];
    // xorshift, so the corpus is fixed without pulling in a rng crate.
    let mut state: u64 = 0x9E3779B97F4A7C15;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };

    for case in 0..300 {
        let len = 1 + (next() % 40) as usize;
        let mut source = String::new();
        for _ in 0..len {
            source.push_str(pieces[(next() % pieces.len() as u64) as usize]);
            source.push(' ');
        }
        source.push('\n');

        if let Err(e) = compile_only(&source) {
            assert!(
                e.is_clean_rejection(),
                "case {case} must be diagnosed, not crash; exit={:?}\nsource: {source:?}\nstderr: {}",
                e.exit_code,
                e.stderr
            );
        }
    }
}

/// A number too large to represent is an error, not infinity.
///
/// `parse::<f64>()` returns `inf` for an overflowing literal rather than Err,
/// so the "malformed number" arm never fired and `1e400` compiled to a silent
/// infinity. Every other numeric form in this lexer refuses to guess.
#[test]
fn test_numeric_overflow_is_diagnosed() {
    expect_rejected("PRINT 1e400\n", "too large");
    expect_rejected("X# = 1.5D400\n", "too large");
    // The largest representable double still works.
    compile_only("PRINT 1.7976931348623157E+308\n").expect("near the maximum is fine");
}

/// A failed block header must not also blame its own terminator.
///
/// `FOR I = 1 2 3` fails, and the NEXT that follows is then orphaned -- so the
/// reader was told "NEXT without matching FOR" about a FOR sitting one line
/// above. Once anything has gone wrong, stray terminators say nothing useful.
#[test]
fn test_a_failed_block_header_does_not_cascade() {
    let e = compile_only("FOR I = 1 2 3\nPRINT I\nNEXT\n").expect_err("must be refused");
    assert!(
        e.contains("expected TO"),
        "the real error must survive: {}",
        e.stderr
    );
    assert!(
        !e.contains("without matching"),
        "the orphaned NEXT must not be reported: {}",
        e.stderr
    );
    assert!(e.contains("1 error"), "exactly one: {}", e.stderr);
}

/// A stray terminator in an otherwise clean program is still reported.
#[test]
fn test_cascade_suppression_only_applies_after_an_error() {
    expect_rejected("PRINT 1\nNEXT\n", "NEXT without matching FOR");
}

/// `RETURN` with no `GOSUB` anywhere is a compile error, not a linker error.
///
/// codegen only defines the GOSUB return stack when it has seen a GOSUB, so a
/// lone RETURN emitted a reference to `_gosub_sp` that nothing defined and the
/// user was shown `ld: undefined reference to _gosub_sp`. Turning that into a
/// diagnostic is the whole reason sema exists.
#[test]
fn test_return_without_gosub_is_diagnosed() {
    expect_rejected("PRINT \"x\"\nRETURN\n", "RETURN");
    expect_rejected("IF 1 = 1 THEN\nRETURN\nEND IF\n", "RETURN");
    // A program that does use GOSUB is unaffected.
    compile_only("GOSUB 100\nEND\n100 PRINT 1\nRETURN\n").expect("GOSUB/RETURN pairs compile");
}

/// SWAP's type check must look at what the operands actually are, not at the
/// suffix of the variable they hang off.
///
/// It compared `a.name.ends_with('$')`, which for `P.N` reads *P* -- a record,
/// carrying no suffix. So swapping a string field with a numeric one passed the
/// check, and codegen then read a string into rax/rdx and stored it into an
/// INTEGER slot: SIGSEGV, exit 139.
#[test]
fn test_swap_of_mismatched_record_fields_is_diagnosed() {
    let ty = "TYPE R\n  N AS STRING * 4\n  V AS INTEGER\nEND TYPE\nDIM P AS R\n";
    expect_rejected(&format!("{ty}SWAP P.N, P.V\n"), "same type");
    expect_rejected(&format!("{ty}SWAP P.V, P.N\n"), "same type");
    // Matching fields still swap.
    compile_only("TYPE R\n  A AS INTEGER\n  B AS INTEGER\nEND TYPE\nDIM P AS R\nSWAP P.A, P.B\n")
        .expect("two numeric fields are a legal SWAP");
}

/// SWAP's two operands must have the same type, not merely both be numbers
/// or both strings: QuickBASIC's rule. Only "string against number" was
/// checked, so an INTEGER swapped with a DOUBLE was converted both ways, and a
/// record swapped with a number reached codegen.
#[test]
fn test_swap_operands_must_have_the_same_type() {
    let ty = "TYPE R\n  N AS STRING * 4\n  V AS INTEGER\n  D AS DOUBLE\nEND TYPE\n\
              TYPE Q\n  V AS INTEGER\nEND TYPE\nDIM P AS R, P2 AS R, O AS Q\nDIM A(3) AS R\n";
    let refused = [
        ("SWAP A%, B#\n", "'A%' is an INTEGER and 'B#' is a DOUBLE"),
        ("SWAP C&, D!\n", "'C&' is a LONG and 'D!' is a SINGLE"),
        (
            "DIM X(3)\nSWAP X(1), N%\n",
            "is a DOUBLE and 'N%' is an INTEGER",
        ),
        (
            "SWAP P.V, P.D\n",
            "'P.V' is an INTEGER and 'P.D' is a DOUBLE",
        ),
        ("SWAP P, Z\n", "'P' is a TYPE R record and 'Z' is a DOUBLE"),
        ("SWAP Z, A(1)\n", "is a TYPE R record"),
        (
            "SWAP P, O\n",
            "'P' is a TYPE R record and 'O' is a TYPE Q record",
        ),
        (
            "DIM N AS INTEGER\nSWAP N, Z\n",
            "'N' is an INTEGER and 'Z' is a DOUBLE",
        ),
    ];
    for (source, expected) in refused {
        expect_rejected(
            &format!("{ty}{source}"),
            "SWAP requires both values to be the same type",
        );
        expect_rejected(&format!("{ty}{source}"), expected);
    }
    // The same type is fine, however it was spelled: a fixed-length string
    // with a variable-length one, two records of one TYPE, a declared type
    // with the matching suffix.
    for source in [
        "SWAP P.N, S$\n",
        "SWAP P, P2\n",
        "SWAP P, A(2)\n",
        "DIM N AS INTEGER\nSWAP N, M%\n",
        "DIM S AS STRING\nSWAP S, P.N\n",
        "SWAP X, Y\n",
    ] {
        if let Err(e) = compile_only(&format!("{ty}{source}")) {
            panic!("{source:?} should pass sema, got:\n{}", e.stderr);
        }
    }
}

/// Out-of-range arguments to the string builtins are refused.
///
/// Each of these returned something plausible instead. The negative-length
/// cases were the worst: `_rt_left` compares the count against the length
/// unsigned, so -1 read as enormous, clamped to the length, and returned the
/// *whole string*. `MID$`'s negative count is worse still -- it is the
/// compiler's own sentinel for the two-argument form, so a program writing one
/// explicitly got "the rest of the string" from a value GW-BASIC rejects.
#[test]
fn test_string_builtin_arguments_are_range_checked() {
    for (source, what) in [
        ("PRINT LEFT$(\"abc\", -1)\n", "LEFT$ negative count"),
        ("PRINT RIGHT$(\"abc\", -1)\n", "RIGHT$ negative count"),
        ("PRINT MID$(\"abc\", 0, 2)\n", "MID$ zero start"),
        ("PRINT MID$(\"abc\", -1, 2)\n", "MID$ negative start"),
        ("PRINT MID$(\"abc\", 1, -1)\n", "MID$ negative count"),
        ("PRINT ASC(\"\")\n", "ASC of the empty string"),
        ("PRINT STRING$(3, \"\")\n", "STRING$ of the empty string"),
        ("PRINT STRING$(3, 256)\n", "STRING$ of a code past 255"),
        ("PRINT STRING$(3, -1)\n", "STRING$ of a negative code"),
    ] {
        let run = crate::common::compile_and_run_raw(source, "").expect("should compile");
        assert_eq!(run.exit_code, Some(1), "{what}: stderr={}", run.stderr);
        assert!(
            run.stderr.contains("Illegal function call"),
            "{what}: stderr={}",
            run.stderr
        );
    }
}

/// The legal forms of the same calls keep working, including MID$ with the
/// length omitted -- which is what the negative sentinel exists for.
#[test]
fn test_string_builtin_legal_arguments_still_work() {
    let output = compile_and_run(
        r#"
PRINT LEFT$("abcdef", 3)
PRINT LEFT$("abc", 0)
PRINT LEFT$("abc", 99)
PRINT RIGHT$("abcdef", 2)
PRINT MID$("abcdef", 3)
PRINT MID$("abcdef", 3, 2)
PRINT MID$("abc", 4)
PRINT ASC("A")
PRINT STRING$(3, "xy")
PRINT STRING$(2, 65)
"#,
    )
    .unwrap();
    let lines = crate::common::lines(&output);
    assert_eq!(
        lines,
        &["abc", "", "abc", "ef", "cdef", "cd", "", "65", "xxx", "AA"]
    );
}

/// A negative base with a fractional exponent has no real result. It used to
/// print `-nan`.
#[test]
fn test_fractional_power_of_a_negative_is_refused() {
    let run =
        crate::common::compile_and_run_raw("A = -8\nPRINT A ^ 0.5\n", "").expect("should compile");
    assert_eq!(run.exit_code, Some(1), "stderr: {}", run.stderr);
    assert!(
        run.stderr.contains("Illegal function call"),
        "stderr: {}",
        run.stderr
    );
}

/// Integral exponents of a negative base are fine, and so is everything else
/// that has a real answer.
#[test]
fn test_powers_that_have_real_answers_still_work() {
    let output = compile_and_run(
        r#"
A = -2
PRINT A ^ 3
PRINT A ^ 2
PRINT 4 ^ 0.5
PRINT 2 ^ -2
PRINT 0 ^ 0
"#,
    )
    .unwrap();
    let lines = crate::common::lines(&output);
    assert_eq!(lines, &["-8", "4", "2", ".25", "1"]);
}

/// CHR$, SPACE$ and STRING$ refuse counts and codes they cannot represent.
///
/// CHR$ kept only the low byte, so CHR$(256) was CHR$(0) and CHR$(-1) was
/// CHR$(255). SPACE$ and STRING$ clamped a negative count to zero and returned
/// the empty string. GW-BASIC calls all four an illegal function call.
#[test]
fn test_character_and_count_arguments_are_range_checked() {
    for (source, what) in [
        ("PRINT CHR$(256)\n", "CHR$ above 255"),
        ("PRINT CHR$(-1)\n", "CHR$ below 0"),
        ("PRINT SPACE$(-1)\n", "SPACE$ negative"),
        ("PRINT STRING$(-1, \"x\")\n", "STRING$ negative"),
    ] {
        let run = crate::common::compile_and_run_raw(source, "").expect("should compile");
        assert_eq!(run.exit_code, Some(1), "{what}: stderr={}", run.stderr);
        assert!(
            run.stderr.contains("Illegal function call"),
            "{what}: stderr={}",
            run.stderr
        );
    }
}

/// The whole legal range still works, both ends included.
#[test]
fn test_character_and_count_legal_arguments() {
    let output = compile_and_run(
        r#"
PRINT ASC(CHR$(0))
PRINT ASC(CHR$(255))
PRINT ASC(CHR$(65))
PRINT "["; SPACE$(0); "]"
PRINT "["; SPACE$(3); "]"
PRINT "["; STRING$(0, "x"); "]"
PRINT "["; STRING$(3, "x"); "]"
PRINT HEX$(255)
"#,
    )
    .unwrap();
    let lines = crate::common::lines(&output);
    assert_eq!(
        lines,
        &["0", "255", "65", "[]", "[   ]", "[]", "[xxx]", "FF"]
    );
}

/// A `DIM ... AS` type must agree with any suffix on the name.
///
/// The identical check has always existed for a FUNCTION's declared result
/// type, and LANGREF states the rule -- but DIM accepted the contradiction
/// silently, leaving no way to tell which of the two the program meant.
#[test]
fn test_dim_suffix_must_agree_with_its_as_clause() {
    expect_rejected("DIM X$ AS INTEGER\n", "different type");
    expect_rejected("DIM X% AS DOUBLE\nX% = 1\n", "different type");
    expect_rejected("DIM A%(3) AS STRING * 4\n", "different type");
    // Agreeing, and unsuffixed, are both fine.
    compile_only("DIM X% AS INTEGER\nDIM Y AS DOUBLE\nDIM S$ AS STRING * 4\nDIM N AS LONG\n")
        .expect("a suffix that agrees, or none at all, is legal");
}

// ---------------------------------------------------------------------------
// Error trapping: ON ERROR GOTO, ERR, ERL
//
// The mechanism is error-status propagation. A trapped `_rt_error` sets
// `_err_pending` and returns; the runtime helper that raised it leaves through
// its own epilogue, generated code tests the flag after every call that can
// fail, a procedure leaves through its epilogue in turn, and main dispatches
// to the handler. Nothing is abandoned, so nothing has to be captured.

/// The handler runs, and ERR and ERL say what happened and where.
#[test]
fn test_on_error_traps_and_reports() {
    let out = compile_and_run(
        r#"
10 ON ERROR GOTO 100
20 PRINT "before"
30 PRINT 1 / 0
40 PRINT "not reached"
50 END
100 PRINT "handled"; ERR; ERL
110 END
"#,
    )
    .unwrap();
    assert_eq!(crate::common::lines(&out), &["before", "handled 11  30"]);
}

/// An error raised from deep inside a runtime helper is trapped too.
///
/// This is the case the whole design is for: `ON ERROR` round an `OPEN` is the
/// commonest vintage idiom, and those errors come from hand-written assembly
/// several frames down, not from a codegen trampoline.
#[test]
fn test_on_error_traps_an_error_raised_inside_a_helper() {
    let out = compile_and_run(
        r#"
10 ON ERROR GOTO 100
20 OPEN "no-such-file-here.txt" FOR INPUT AS #1
30 PRINT "not reached"
40 END
100 PRINT "trapped"; ERR
110 END
"#,
    )
    .unwrap();
    assert_eq!(out.trim(), "trapped 53");
}

/// `ERROR n` is trapped like any other error, which is how a program tests its
/// own handler.
#[test]
fn test_on_error_traps_the_error_statement() {
    let out =
        compile_and_run("10 ON ERROR GOTO 100\n20 ERROR 62\n30 END\n100 PRINT ERR\n110 END\n")
            .unwrap();
    assert_eq!(out.trim(), "62");
}

/// `ERROR n` sets ERR to n even for a number GW-BASIC has no message for,
/// which is how a program raises errors of its own: `ERROR 200` and then
/// `IF ERR = 200` in the handler.
///
/// ERR used to be found by looking the message up in the table, and every
/// unlisted number shares the one "Unprintable error" message, which the table
/// does not list -- so ERR was 0 and the idiom failed silently. Listed numbers
/// were unaffected, apart from a number that shares its message with another:
/// `ERROR 7` and the GOSUB overflow both say "Out of memory".
#[test]
fn test_on_error_traps_an_unlisted_error_number() {
    let out = compile_and_run(
        "10 ON ERROR GOTO 100\n20 ERROR 200\n30 ERROR 7\n40 ERROR 1\n50 ERROR 255\n60 END\n\
         100 PRINT ERR; ERL\n110 RESUME NEXT\n",
    )
    .unwrap();
    assert_eq!(
        crate::common::lines(&out),
        vec!["200  20", "7  30", "1  40", "255  50"]
    );
}

/// Untrapped, an unlisted number still reports GW-BASIC's "Unprintable
/// error", with its line.
#[test]
fn test_unlisted_error_number_untrapped_reports_its_line() {
    let run = compile_and_run_raw("10 PRINT \"x\"\n20 ERROR 200\n", "").expect("should compile");
    assert_eq!(run.exit_code, Some(1));
    assert_eq!(run.stderr.trim(), "?Unprintable error in 20");
}

/// `ON ERROR GOTO 0` puts the fatal path back.
#[test]
fn test_on_error_goto_zero_disarms() {
    let run = compile_and_run_raw(
        "10 ON ERROR GOTO 100\n20 ON ERROR GOTO 0\n30 PRINT 1 / 0\n40 END\n100 PRINT \"no\"\n110 END\n",
        "",
    )
    .expect("should compile");
    assert_eq!(run.exit_code, Some(1), "disarmed, so the error is fatal");
    assert!(run.stderr.contains("Division by zero"), "{:?}", run.stderr);
    assert!(!run.stdout.contains("no"), "the handler must not run");
}

/// An error inside the handler is fatal rather than looping through it.
#[test]
fn test_error_inside_the_handler_is_fatal() {
    let run = compile_and_run_raw(
        "10 ON ERROR GOTO 100\n20 PRINT 1 / 0\n30 END\n100 PRINT \"in handler\"\n110 PRINT 1 / 0\n120 END\n",
        "",
    )
    .expect("should compile");
    assert_eq!(run.exit_code, Some(1));
    assert!(
        run.stdout.contains("in handler"),
        "the handler did run once"
    );
    assert!(run.stderr.contains("Division by zero"));
}

/// The handler can carry on with the program, and the variables it reads are
/// the ones the program actually wrote.
///
/// The error leaves every intervening frame, so anything the compiler was
/// holding in a register has to be back in memory by then.
#[test]
fn test_state_survives_the_unwind() {
    let out = compile_and_run(
        r#"
10 ON ERROR GOTO 200
20 T = 0
30 FOR I = 1 TO 5
40   T = T + I
50 NEXT I
60 PRINT 1 / 0
70 END
200 PRINT "T="; T; "I="; I
210 END
"#,
    )
    .unwrap();
    assert_eq!(
        out.trim(),
        "T= 15 I= 6",
        "the loop's own variables are intact"
    );
}

/// An error inside a SUB unwinds to the module-level handler.
#[test]
fn test_error_inside_a_procedure_is_trapped() {
    let out = compile_and_run(
        r#"
10 ON ERROR GOTO 100
20 CALL Boom
30 PRINT "not reached"
40 END
100 PRINT "trapped"; ERR
110 END
SUB Boom
  PRINT 1 / 0
END SUB
"#,
    )
    .unwrap();
    assert_eq!(out.trim(), "trapped 11");
}

/// A program that never traps carries none of the machinery: no trap state
/// is read or written, and there is no handler function.
///
/// `_err_line` is not in the list. It is not trap state alone: a runtime
/// helper given no line reports the one stored there, so every program
/// stores it before each call that can fail -- `PRINT` here -- and a failed
/// OPEN says "?File not found in 20" rather than a bare "?File not found".
#[test]
fn test_no_cost_without_on_error() {
    let src = "PRINT 1\nFOR I = 1 TO 3\nPRINT I\nNEXT I\n";
    let clif = crate::common::compile_to_clif(src).unwrap();
    for symbol in [
        "_err_handler",
        "_err_pending",
        "_err_active",
        "_err_resume_label",
        "_err_handler_fn",
    ] {
        assert!(
            !crate::common::uses_symbol(&clif, symbol),
            "{symbol} should not appear in a program with no ON ERROR"
        );
    }

    // The same program with ON ERROR does use them, so the check above is
    // looking at the right names.
    let clif = crate::common::compile_to_clif(&format!(
        "10 ON ERROR GOTO 100\n{src}90 END\n100 RESUME NEXT\n"
    ))
    .unwrap();
    for symbol in ["_err_pending", "_err_line", "_err_handler_fn"] {
        assert!(crate::common::uses_symbol(&clif, symbol), "{symbol}");
    }
}

/// `--unsafe` removes the checks a handler exists to catch, so the pair is
/// refused rather than leaving a handler that looks right and never runs.
#[test]
fn test_on_error_with_unsafe_is_refused() {
    let err = crate::common::compile_only_flags(
        "10 ON ERROR GOTO 100\n20 PRINT 1 / 0\n30 END\n100 END\n",
        &["--unsafe"],
    )
    .expect_err("ON ERROR plus --unsafe must be refused");
    assert!(
        err.contains("--unsafe"),
        "expected the reason, got: {}",
        err.stderr
    );
    assert!(err.is_clean_rejection());
}

/// The handler must be module-level code, not a line inside a procedure.
#[test]
fn test_on_error_scope_is_checked() {
    let err = compile_only("SUB S\n10 ON ERROR GOTO 20\n20 END\nEND SUB\nCALL S\n")
        .expect_err("ON ERROR inside a procedure must be refused");
    assert!(err.is_clean_rejection(), "got: {}", err.stderr);

    let err = compile_only("10 ON ERROR GOTO 900\n20 END\nSUB S\n900 PRINT 1\nEND SUB\n")
        .expect_err("a handler inside a procedure must be refused");
    assert!(err.is_clean_rejection(), "got: {}", err.stderr);
}

/// A GOSUB interrupted by a trapped error still returns correctly.
///
/// The GOSUB stack is a separate software stack, independent of `rsp`, so the
/// unwind does not disturb it -- deliberately, because that is what lets a
/// handler carry on from a subroutine the error interrupted, as GW-BASIC does.
#[test]
fn test_gosub_survives_a_trap() {
    let out = compile_and_run(
        r#"
10 ON ERROR GOTO 200
20 GOSUB 100
30 PRINT "back"
40 END
100 PRINT "in sub"
110 PRINT 1 / 0
120 RETURN
200 PRINT "trapped"
210 RETURN
"#,
    )
    .unwrap();
    assert_eq!(
        crate::common::lines(&out),
        &["in sub", "trapped", "back"],
        "the handler's RETURN goes back to the statement after the GOSUB"
    );
}

/// A GOSUB inside a procedure works in a trapping program too.
///
/// The handler runs on top of the procedure's frame, so the GOSUB's return
/// site is still there when it RESUMEs; and a RESUME <label> that leaves the
/// procedure drops the GOSUBs it made, because each procedure puts the GOSUB
/// stack back as it found it on the way out.
#[test]
fn test_gosub_inside_a_procedure_when_trapping() {
    let out = compile_and_run(
        r#"
10 ON ERROR GOTO 100
20 CALL S
30 CALL T
40 GOSUB 300
50 PRINT "done"
60 END
100 PRINT "trapped"; ERR
110 IF ERL = 600 THEN RESUME 40
120 RESUME NEXT
300 PRINT "main gosub"
310 RETURN
SUB S
  GOSUB 500
  PRINT "back in S"
  EXIT SUB
500 ERROR 5
  PRINT "after error"
  RETURN
END SUB
SUB T
  GOSUB 600
  PRINT "never"
  EXIT SUB
600 ERROR 7
  RETURN
END SUB
"#,
    )
    .unwrap();
    assert_eq!(
        crate::common::lines(&out),
        &[
            "trapped 5",
            "after error",
            "back in S",
            "trapped 7",
            "main gosub",
            "done"
        ]
    );
}

/// `RESUME` retries the statement that failed.
///
/// The handler fixes the cause, so the retry succeeds. `N` proves it re-entered
/// at the failing statement rather than at the head of its line.
#[test]
fn test_resume_retries_the_failing_statement() {
    let out = compile_and_run(
        r#"
10 ON ERROR GOTO 100
20 D = 0
30 N = N + 1 : X = 1 / D
40 PRINT N; X
50 END
100 D = 2
110 RESUME
"#,
    )
    .unwrap();
    // "1" then "0.5": this compiler prints a leading zero where
    // GW-BASIC does not, and numbers carry no padding.
    assert_eq!(
        out.trim(),
        "1  .5",
        "N stayed 1 and the division then worked"
    );
}

/// `RESUME NEXT` continues at the statement after the one that failed, even
/// when that is mid-line.
///
/// This is the case per-statement resume points exist for: `A=1 : B=2` on one
/// line is how listings saved memory, and resuming at the head of the line
/// would re-run work and loop forever here.
#[test]
fn test_resume_next_is_exact_mid_line() {
    let out = compile_and_run(
        r#"
10 ON ERROR GOTO 100
20 C = 9
30 N = N + 1 : B = 1 / 0 : C = 3
40 PRINT N; B; C
50 END
100 RESUME NEXT
"#,
    )
    .unwrap();
    assert_eq!(out.trim(), "1  0  3", "N=1, B=0, C=3");
}

/// `RESUME NEXT` from the last statement of a FOR body continues the loop.
///
/// Nothing special makes this work: `_rn` sits where the next code does, and
/// the next code after a body's last statement is the increment and the
/// back-jump.
#[test]
fn test_resume_next_continues_a_loop() {
    let out = compile_and_run(
        r#"
10 ON ERROR GOTO 100
20 FOR I = 1 TO 3
30   T = T + 1
40   X = 1 / (I - 2)
50 NEXT I
60 PRINT T; I
70 END
100 RESUME NEXT
"#,
    )
    .unwrap();
    assert_eq!(
        out.trim(),
        "3  4",
        "all three iterations ran; falling out would give 2"
    );
}

/// `RESUME <line>` jumps, and skips whatever lies between.
#[test]
fn test_resume_at_a_line() {
    let out = compile_and_run(
        r#"
10 ON ERROR GOTO 100
20 PRINT 1 / 0
30 PRINT "skipped"
40 PRINT "landed"
50 END
100 RESUME 40
"#,
    )
    .unwrap();
    assert_eq!(out.trim(), "landed");
}

/// The classic retry loop: try, fail, fix, try again.
#[test]
fn test_resume_retry_loop() {
    let out = compile_and_run(
        r#"
10 ON ERROR GOTO 200
20 Tries = 0
30 Divisor = 0
40 Tries = Tries + 1
50 R = 100 / Divisor
60 PRINT "took"; Tries; "tries, got"; R
70 END
200 Divisor = Divisor + 4
210 RESUME
"#,
    )
    .unwrap();
    assert_eq!(out.trim(), "took 1 tries, got 25");
}

/// `RESUME` with no error active is refused at run time, and is not itself
/// trappable -- trapping it would loop through the handler forever.
#[test]
fn test_resume_without_an_error_is_fatal() {
    let run = compile_and_run_raw(
        "10 ON ERROR GOTO 100\n20 GOTO 100\n30 END\n100 RESUME\n",
        "",
    )
    .expect("should compile");
    assert_eq!(run.exit_code, Some(1));
    assert!(
        run.stderr.contains("RESUME without error"),
        "got: {:?}",
        run.stderr
    );
}

/// RESUME goes back into the procedure that raised the error, as in
/// QuickBASIC: the handler runs on top of the faulting frame, so the
/// statement is still there to retry, or to continue after.
#[test]
fn test_resume_into_a_procedure() {
    let out = compile_and_run(
        r#"
10 ON ERROR GOTO 100
20 D = 0
30 CALL B
40 PRINT F(3)
50 PRINT "landed"
60 END
100 PRINT "trapped"; ERR
110 IF ERR = 5 THEN RESUME NEXT
120 D = 4
130 RESUME
SUB B
  SHARED D
  X = 8 / D
  PRINT "B"; X
END SUB
FUNCTION F(N)
  F = N
900 ERROR 5
  F = F * 10
END FUNCTION
"#,
    )
    .unwrap();
    assert_eq!(
        crate::common::lines(&out),
        &["trapped 11", "B 2", "trapped 5", "30", "landed"]
    );

    // `RESUME <line>` leaves the procedure for that line.
    let ok = "10 ON ERROR GOTO 100\n20 CALL B\n30 PRINT \"skipped\"\n40 PRINT \"landed\"\n50 END\n\
              100 RESUME 40\nSUB B\nPRINT 1 / 0\nPRINT \"no\"\nEND SUB\n";
    assert_eq!(compile_and_run(ok).unwrap().trim(), "landed");
}

/// A recursive procedure's error resumes in the frame that raised it, and a
/// RESUME <label> from deep inside unwinds every one of them.
#[test]
fn test_resume_in_a_recursive_procedure() {
    let out = compile_and_run(
        r#"
10 ON ERROR GOTO 100
20 PRINT R(3)
30 ON ERROR GOTO 200
40 PRINT R(3)
50 PRINT "unwound"
60 END
100 RESUME NEXT
200 RESUME 50
FUNCTION R(N)
  IF N = 0 THEN ERROR 5: R = 100: EXIT FUNCTION
  R = R(N - 1) + N
END FUNCTION
"#,
    )
    .unwrap();
    assert_eq!(crate::common::lines(&out), &["106", "unwound"]);
}

/// A statement that continues after a call returns is still resumable.
///
/// `X = F(1) / D` divides after `F` comes back, so the error belongs to the
/// module-level statement even though a procedure ran inside it.
#[test]
fn test_resume_after_a_call_that_returned() {
    let out = compile_and_run(
        r#"
10 ON ERROR GOTO 100
20 D = 0
30 X = F(1) / D
40 PRINT X
50 END
100 D = 4
110 RESUME
FUNCTION F(N)
  F = N + 7
END FUNCTION
"#,
    )
    .unwrap();
    assert_eq!(out.trim(), "2");
}

/// `RESUME` needs a handler to return from, and belongs at module level.
#[test]
fn test_resume_is_checked_at_compile_time() {
    let err = compile_only("10 PRINT 1\n20 RESUME\n").expect_err("RESUME needs an ON ERROR");
    assert!(err.contains("RESUME"), "got: {}", err.stderr);
    assert!(err.is_clean_rejection());

    let err =
        compile_only("10 ON ERROR GOTO 100\n20 CALL B\n30 END\n100 END\nSUB B\nRESUME\nEND SUB\n")
            .expect_err("RESUME inside a procedure must be refused");
    assert!(err.is_clean_rejection(), "got: {}", err.stderr);

    let err = compile_only("10 ON ERROR GOTO 100\n20 PRINT 1\n30 END\n100 RESUME 999\n")
        .expect_err("RESUME must name a line that exists");
    assert!(err.contains("RESUME"), "got: {}", err.stderr);
}

/// `RESUME NEXT` is exact however deeply the failing statement is nested.
///
/// The resume point is a position in the emitted code, so an IF inside a FOR
/// inside a WHILE needs nothing special -- which is the claim this checks.
#[test]
fn test_resume_next_from_a_deeply_nested_statement() {
    let out = compile_and_run(
        r#"
10 ON ERROR GOTO 200
20 W = 0
30 WHILE W < 2
40   FOR I = 1 TO 3
50     IF I = 2 THEN T = T + 1 : X = 1 / 0 : T = T + 10
60     V = V + 1
70   NEXT I
80   W = W + 1
90 WEND
100 PRINT T; V; W
110 END
200 RESUME NEXT
"#,
    )
    .unwrap();
    // Two passes of the loop; on I=2 the divide fails and RESUME NEXT lands on
    // `T = T + 10`, then the loop and the WHILE both carry on normally.
    assert_eq!(out.trim(), "22  6  2", "T=22, V=6, W=2");
}

/// `RESUME NEXT` from the last statement of the program just ends it.
///
/// The handler is put ahead of the failure on purpose, so that the statement
/// that fails really is the last one emitted and `_rn` for it is main's
/// epilogue.
#[test]
fn test_resume_next_off_the_end() {
    let run = compile_and_run_raw(
        "10 GOTO 30\n20 RESUME NEXT\n30 ON ERROR GOTO 20\n40 PRINT 1 / 0\n",
        "",
    )
    .expect("should compile");
    run.assert_ran_to_completion("RESUME NEXT past the last statement");
}

/// An error two procedure frames deep reaches main's handler with the right
/// ERR and ERL, and the program carries on from the handler. Inner has no
/// line numbers, so ERL is the physical line of its ERROR, as the error
/// message would say.
#[test]
fn test_error_two_procedures_deep_is_trapped() {
    let out = compile_and_run(
        r#"
10 ON ERROR GOTO 100
20 CALL Outer
30 PRINT "not reached"
40 END
100 PRINT "trapped"; ERR; ERL
110 PRINT "after"
120 END
SUB Outer
  CALL Inner
  PRINT "not reached either"
END SUB
SUB Inner
  ERROR 6
END SUB
"#,
    )
    .unwrap();
    assert_eq!(crate::common::lines(&out), &["trapped 6  14", "after"]);
}

/// An error raised mid-expression, trapped and resumed a million times, must
/// leave the stack where it was each time.
///
/// Each expression has a temporary on the stack when its error is raised --
/// one by an inline check, one inside a runtime helper. A trap that left the
/// temporary there would leak 16 bytes per error and run out of stack long
/// before the loop ends.
#[test]
fn test_trapping_mid_expression_does_not_leak_stack() {
    let run = compile_and_run_raw(
        r#"
10 ON ERROR GOTO 100
15 A$ = "abc"
20 FOR I& = 1 TO 500000
30 X# = I& + (Y# / Z#) * 2
35 P& = I& + INSTR(Z%, A$, "b") * 2
40 NEXT I&
50 PRINT "done"; N&
60 END
100 N& = N& + 1
110 RESUME NEXT
"#,
        "",
    )
    .unwrap();
    run.assert_ran_to_completion("a million trapped errors");
    assert_eq!(run.lines(), &["done 1000000"]);
}

/// Every runtime helper that can raise an error is trapped, resumed past,
/// and leaves the program in a state that can carry on and exit cleanly.
#[test]
fn test_every_fallible_helper_traps_and_resumes() {
    let run = compile_and_run_raw(
        r#"
10 ON ERROR GOTO 900
20 OPEN "x.txt" FOR OUTPUT AS #1
30 PRINT #1, "one line"
40 OPEN "x.txt" FOR INPUT AS #1
50 CLOSE #1
60 OPEN "x.txt" FOR INPUT AS #1
70 LINE INPUT #1, A$
80 LINE INPUT #1, A$
90 CLOSE #1
100 OPEN "no-such-file.txt" FOR INPUT AS #2
110 PRINT #3, "nowhere"
120 PRINT #3, 1.5
130 WRITE #3, 2
140 LINE INPUT #3, B$
150 GET #4, 1
160 PUT #4, 1
170 OPEN "r.dat" FOR RANDOM AS #5 LEN = 4
180 FIELD #5, 8 AS F$
190 OPEN "s.txt" FOR OUTPUT AS #6
200 FIELD #6, 2 AS G$
210 V% = CVI("x")
220 P% = INSTR(0, "abc", "b")
230 LOCK #7
240 PRINT "codes"; C$
250 PRINT "A$="; A$; " V%="; V%; " P%="; P%
260 END
900 C$ = C$ + STR$(ERR)
910 RESUME NEXT
"#,
        "",
    )
    .unwrap();
    run.assert_ran_to_completion("trapped helper errors");
    assert_eq!(
        run.lines(),
        &[
            "codes 55 62 53 52 52 52 52 52 52 50 54 5 5 52",
            "A$=one line V%= 0  P%= 0"
        ]
    );
}

/// `ERROR n` inside a procedure is trapped by main's handler.
#[test]
fn test_error_statement_inside_a_procedure_is_trapped() {
    let out = compile_and_run(
        "10 ON ERROR GOTO 100\n20 CALL S\n30 END\n100 PRINT \"ERR\"; ERR\n110 END\n\
         SUB S\n  ERROR 70\nEND SUB\n",
    )
    .unwrap();
    assert_eq!(out.trim(), "ERR 70");
}

/// A procedure's error passed up through the middle of a call sequence that
/// has saved registers on main's stack -- INSTR's arguments -- still lands
/// in the handler with main's frame intact, half a million times over, and
/// the program then exits cleanly to the C runtime.
#[test]
fn test_procedure_error_mid_call_sequence_resumes_by_line() {
    let run = compile_and_run_raw(
        r#"
10 ON ERROR GOTO 100
15 A$ = "abcdef"
20 FOR I& = 1 TO 500000
30 P& = INSTR(1, A$, MID$(A$, F%(0), 1))
40 NEXT I&
50 PRINT "done"; N&
60 END
100 N& = N& + 1
110 RESUME 40
FUNCTION F%(D%)
  F% = 1 \ D%
END FUNCTION
"#,
        "",
    )
    .unwrap();
    run.assert_ran_to_completion("procedure errors resumed by line");
    assert_eq!(run.lines(), &["done 500000"]);
}

/// A DIM or REDIM that fails leaves the array as it was.
///
/// The new bounds used to be written into the descriptor one by one as they
/// were evaluated, and checked afterwards. A trapped error -- a bound below
/// its lower one, or a size too large to address -- then left the new bounds
/// beside the old element block, and RESUME NEXT carried on with subscripts
/// that passed the bounds check and indexed far past the block's end.
#[test]
fn test_failed_redim_leaves_the_array_unchanged() {
    let out = compile_and_run(
        r#"
10 ON ERROR GOTO 100
20 DIM A(10, 10)
30 REDIM A(1000, -1)
40 PRINT UBOUND(A, 1); UBOUND(A, 2)
50 A(10, 10) = 5: PRINT A(10, 10)
60 DIM B%(1, 1, 1, 1)
70 REDIM B%(65535, 65535, 65535, 65535)
80 PRINT UBOUND(B%, 1)
90 B%(1000, 1, 1, 1) = 1
95 END
100 PRINT "error"; ERR
110 RESUME NEXT
"#,
    )
    .unwrap();
    assert_eq!(
        crate::common::lines(&out),
        &["error 9", "10  10", "5", "error 7", "1", "error 9"]
    );
}

/// `ON ERROR GOTO 0` inside a handler stops the program with the error the
/// handler was given, as GW-BASIC and QuickBASIC do: it is how a handler
/// says "I cannot deal with this one". It used to disarm the handler and
/// carry on, so the error was silently swallowed.
#[test]
fn test_on_error_goto_0_in_a_handler_reraises() {
    let src = "10 ON ERROR GOTO 100\n20 PRINT 1 / 0\n30 PRINT \"nope\"\n40 END\n\
               100 IF ERR = 53 THEN RESUME NEXT\n110 ON ERROR GOTO 0\n";
    let run = compile_and_run_raw(src, "").expect("should compile");
    assert_eq!(run.exit_code, Some(1), "stdout {:?}", run.stdout);
    assert!(
        run.stderr.contains("Division by zero in 20"),
        "got: {:?}",
        run.stderr
    );
    assert!(!run.stdout.contains("nope"));

    // Outside a handler it only disarms trapping.
    let src = "10 ON ERROR GOTO 100\n20 ON ERROR GOTO 0\n30 PRINT \"armed no more\"\n40 END\n100 RESUME NEXT\n";
    assert_eq!(compile_and_run(src).unwrap().trim(), "armed no more");
}

/// A handler that leaves by GOTO -- re-arming with ON ERROR first -- carries
/// on as the program, as in GW-BASIC. Into a FOR loop, the loop keeps its
/// limit and step: the handler is main compiled a second time, and the
/// loop it jumps into is that copy's, which used to have none, so the loop
/// ended at the first NEXT.
#[test]
fn test_handler_leaving_by_goto_into_a_loop() {
    let out = compile_and_run(
        "10 ON ERROR GOTO 100\n20 FOR I = 1 TO 5\n30 X = 1 / 0\n40 NEXT I\n\
         50 PRINT \"done\"; N; I\n60 END\n100 N = N + 1: ON ERROR GOTO 100: GOTO 40\n",
    )
    .unwrap();
    assert_eq!(out.trim(), "done 5  6");
}

/// Trapping errors over and over while running the handler's code, which
/// is what a handler that leaves by GOTO does, does not grow the stack.
/// Each such error used to call the handler again from inside itself, and
/// enough of them overflowed the stack.
#[test]
fn test_repeated_traps_after_goto_out_of_a_handler() {
    let out = compile_and_run(
        "10 ON ERROR GOTO 100\n20 X = 1 / 0\n30 N = N + 1\n40 IF N < 1000000 THEN X = 1 / 0\n\
         50 PRINT N\n60 END\n100 ON ERROR GOTO 100: GOTO 30\n",
    )
    .unwrap();
    assert_eq!(out.trim(), "1000000");
}

/// An error raised in code the handler reached by GOTO is handled there,
/// and RESUME NEXT goes on after the statement that raised it.
#[test]
fn test_resume_after_an_error_in_the_handlers_code() {
    let out = compile_and_run(
        "10 ON ERROR GOTO 100\n20 X = 1 / 0\n30 PRINT \"never\"\n40 END\n\
         100 PRINT \"h1\"\n110 ON ERROR GOTO 200\n120 GOTO 300\n\
         200 PRINT \"h2\"; ERL\n210 RESUME NEXT\n300 Y = 1 / 0\n310 PRINT \"after 300\"\n320 END\n",
    )
    .unwrap();
    assert_eq!(
        crate::common::lines(&out),
        vec!["h1", "h2 300", "after 300"]
    );
}

/// A statement that faults after making a string temporary -- or before,
/// with one still to come -- compiles, and RESUME NEXT goes on past it.
/// Its temporaries were freed in the statement's next block, where RESUME
/// NEXT arrives from paths that never made them: the verifier refused
/// these, in main for a check ahead of the temporary and in the handler's
/// copy of main for any.
#[test]
fn test_resume_next_past_a_statement_with_string_temporaries() {
    let out = compile_and_run(
        "ON ERROR GOTO H\nDIM A$(2)\nB$ = \"b\"\nI = 7\n\
         X$ = A$(I) + B$ + \"x\"\nY$ = MID$(B$ + \"r\", 0)\n\
         PRINT \"[\"; X$; \"][\"; Y$; \"]\"\nEND\nH:\nPRINT ERR;\nRESUME NEXT\n",
    )
    .unwrap();
    assert_eq!(crate::common::lines(&out), vec!["9  5 [][]"]);
}

/// A CONST cannot be the target of anything that stores into it.
///
/// Every one of these compiled, and the store went nowhere: the name is
/// replaced by its value wherever it is read, so `CONST MAX = 100: MAX = 5:
/// PRINT MAX` printed 100. QuickBASIC refuses them all ("Duplicate
/// definition").
#[test]
fn test_a_const_cannot_be_assigned() {
    let cases = [
        "CONST MAX = 100: MAX = 5: PRINT MAX\n",
        "CONST MAX = 100\nLET MAX = 5\n",
        "CONST MAX = 100\nFOR MAX = 1 TO 2: NEXT\n",
        "CONST MAX = 100\nINPUT MAX\n",
        "CONST MAX = 100\nINPUT \"n\"; A, MAX\n",
        "CONST MAX = 100\nREAD MAX\nDATA 1\n",
        "CONST M$ = \"x\"\nLINE INPUT M$\n",
        "CONST MAX = 100\nX = 1\nSWAP MAX, X\n",
        "CONST MAX = 100\nX = 1\nSWAP X, MAX\n",
        "CONST M$ = \"abc\"\nMID$(M$, 1) = \"z\"\n",
        "CONST M$ = \"abc\"\nLSET M$ = \"z\"\n",
        // Inside a procedure too: a module-level CONST is visible there.
        "CONST MAX = 100\nSUB S\nMAX = 1\nEND SUB\nS\n",
    ];
    for source in cases {
        expect_rejected(source, "is a CONST");
    }
    // Reading one is of course still fine.
    let out = compile_and_run("CONST MAX = 100\nX = MAX: PRINT X; MAX\n").unwrap();
    assert_eq!(crate::common::lines(&out), &["100  100"]);
}

/// A parameter and a FUNCTION result must be variable-length strings, as
/// QuickBASIC requires. A `STRING * 8` parameter was accepted and its width
/// ignored, and a `STRING * 3` result failed later as a confusing "type
/// mismatch" on the assignment to the FUNCTION's name.
#[test]
fn test_fixed_length_parameters_and_results_are_refused() {
    let cases = [
        (
            "SUB S(T AS STRING * 8)\nPRINT T\nEND SUB\nS \"x\"\n",
            "parameter 'T' of 'S' is declared AS STRING * 8",
        ),
        (
            "FUNCTION F(N, BYVAL T AS STRING * 2)\nF = N\nEND FUNCTION\nPRINT F(1, \"x\")\n",
            "parameter 'T' of 'F' is declared AS STRING * 2",
        ),
        (
            "FUNCTION F AS STRING * 3\nF = \"abc\"\nEND FUNCTION\nPRINT F\n",
            "the result of 'F' is declared AS STRING * 3",
        ),
        (
            "DECLARE SUB S (T AS STRING * 8)\nSUB S (T AS STRING)\nEND SUB\n",
            "parameter 'T' of 'S' is declared AS STRING * 8",
        ),
    ];
    for (source, expected) in cases {
        expect_rejected(source, expected);
        expect_rejected(source, "must be a variable-length string");
        let err = compile_only(source).unwrap_err();
        assert!(
            !err.contains("type mismatch"),
            "{source:?} should be refused for the declaration alone:\n{}",
            err.stderr
        );
    }
}

// ---- Main's scalars and the handler ----
//
// In a trapping program main's scalars live in SSA values unless the
// handler can reach a statement that mentions them. These pin down what the
// handler must still see and change, whichever way a variable lives.

/// What the handler writes, main reads after RESUME and after RESUME NEXT;
/// and a variable the handler never mentions keeps its value across both.
#[test]
fn test_handler_writes_are_seen_after_resume() {
    let out = compile_and_run(
        "ON ERROR GOTO H\nK = 7\nD = 0\nX = 10 / D\nPRINT X; D; N; K\n\
         M = 1\nY = 1 / 0\nPRINT Y; N; K\nEND\n\
         H:\nN = N + 1\nIF M = 0 THEN D = 2: RESUME\nRESUME NEXT\n",
    )
    .unwrap();
    assert_eq!(crate::common::lines(&out), vec!["5  2  1  7", "0  2  7"]);
}

/// The handler reads what main wrote just before the fault.
#[test]
fn test_handler_reads_what_main_just_wrote() {
    let out = compile_and_run(
        "ON ERROR GOTO H\nFOR I = 1 TO 3\nV = I * 10\nZ = 1 / 0\nNEXT\nEND\n\
         H:\nPRINT V;\nRESUME NEXT\n",
    )
    .unwrap();
    assert_eq!(out.trim(), "10  20  30");
}

/// A handler that leaves by GOTO runs main's code, which reads variables
/// main set and the handler did not.
#[test]
fn test_handler_goto_into_code_using_mains_variables() {
    let out = compile_and_run(
        "ON ERROR GOTO H\nA = 1: B = 2\nFOR I = 1 TO 3: S = S + I: NEXT\n\
         X = 1 / 0\nPRINT \"never\"\nTail:\nPRINT A; B; S; C; I\nEND\n\
         H:\nC = 5\nGOTO Tail\n",
    )
    .unwrap();
    assert_eq!(out.trim(), "1  2  6  5  4");
}

/// A subroutine the handler GOSUBs to writes variables main reads.
#[test]
fn test_handler_gosub_writes_mains_variables() {
    let out = compile_and_run(
        "ON ERROR GOTO H\nGOSUB Fix\nX = 1 / 0\nPRINT W; Q\nEND\n\
         H:\nGOSUB Fix\nRESUME NEXT\nFix:\nW = 42: Q = Q + 1\nRETURN\n",
    )
    .unwrap();
    assert_eq!(out.trim(), "42  2");
}

/// Two handlers, armed one after the other, each write what main reads.
#[test]
fn test_two_handlers_at_different_times() {
    let out = compile_and_run(
        "ON ERROR GOTO H1\nX = 1 / 0\nON ERROR GOTO H2\nY = 1 / 0\nPRINT P; Q\nEND\n\
         H1:\nP = 1: RESUME NEXT\nH2:\nQ = P + 1: RESUME NEXT\n",
    )
    .unwrap();
    assert_eq!(out.trim(), "1  2");
}

/// A loop whose counter and totals the handler never mentions, faulting
/// every third iteration, keeps counting through RESUME NEXT.
#[test]
fn test_loop_the_handler_never_mentions_survives_faults() {
    let out = compile_and_run(
        "ON ERROR GOTO H\nFOR I% = 1 TO 30\nT = T + 1\n\
         IF I% MOD 3 = 0 THEN X = 1 / 0: S = S + 100\nS = S + I%\nNEXT I%\n\
         PRINT T; S; E; I%\nEND\nH:\nE = E + 1: RESUME NEXT\n",
    )
    .unwrap();
    assert_eq!(out.trim(), "30  1465  10  31");
}

/// RESUME to a label inside a loop carries on with the loop.
#[test]
fn test_resume_to_a_label_inside_a_loop() {
    let out = compile_and_run(
        "ON ERROR GOTO H\nFOR I = 1 TO 5\nIF I = 3 THEN X = 1 / 0\nBack:\nS = S + I\nNEXT I\n\
         PRINT S; E; I\nEND\nH:\nE = E + 1: RESUME Back\n",
    )
    .unwrap();
    assert_eq!(out.trim(), "15  1  6");
}

/// A trapped error during procedure prologue parameter coercion (e.g., BYVAL
/// INTEGER overflow) unwinds to the procedure epilogue without corrupting
/// `_gosub_sp` from an uninitialized stack slot.
#[test]
fn test_prologue_overflow_preserves_gosub_stack() {
    let out = compile_and_run(
        "ON ERROR GOTO H\n\
         GOSUB DoWork\n\
         PRINT \"back\"; E\n\
         END\n\
         DoWork:\n\
         CALL TakesInt(100000)\n\
         RETURN\n\
         H:\n\
         E = ERR\n\
         RESUME NEXT\n\
         SUB TakesInt(BYVAL X AS INTEGER)\n\
         PRINT X\n\
         END SUB\n",
    )
    .unwrap();
    assert_eq!(out.trim(), "back 6");
}

/// An array whose element is passed by reference must be locked as soon as its
/// address is computed, before later arguments are evaluated (so a FUNCTION in
/// a later argument cannot ERASE/REDIM it out from under the pointer), and
/// unlocked if a later argument raises a trapped error.
#[test]
fn test_byref_array_arg_locked_during_later_arg_eval() {
    let out = compile_and_run(
        "ON ERROR GOTO H\n\
         DIM SHARED A(5)\n\
         A(2) = 99\n\
         CALL Pair(A(2), Killer())\n\
         PRINT \"after1\"; A(2); E\n\
         CALL Pair(A(2), Boom())\n\
         ERASE A\n\
         PRINT \"erased\"\n\
         END\n\
         H:\n\
         E = ERR\n\
         RESUME NEXT\n\
         FUNCTION Killer()\n\
         ERASE A\n\
         Killer = 1\n\
         END FUNCTION\n\
         FUNCTION Boom()\n\
         Boom = 1 / 0\n\
         END FUNCTION\n\
         SUB Pair(X, Y)\n\
         X = X + Y\n\
         END SUB\n",
    )
    .unwrap();
    assert_eq!(crate::common::lines(&out), vec!["after1 100  10", "erased"]);
}

/// A string FUNCTION whose return variable was bound by FIELD must not cause
/// the caller to free() an interior pointer into the random-file record buffer.
#[test]
fn test_function_returning_field_bound_string() {
    let out = compile_and_run(
        "OPEN \"f_ret.dat\" FOR RANDOM AS #1 LEN = 16\n\
         S$ = ReadField$()\n\
         S$ = \"ok\"\n\
         PRINT \"[\"; ReadField$(); \"|\"; S$; \"]\"\n\
         CLOSE #1\n\
         END\n\
         FUNCTION ReadField$()\n\
         FIELD #1, 4 AS Skip$, 4 AS ReadField$\n\
         LSET ReadField$ = \"ABCD\"\n\
         END FUNCTION\n",
    )
    .unwrap();
    assert_eq!(out.trim(), "[ABCD|ok]");
}

/// Type errors in MID$, record fields, control conditions, SELECT CASE,
/// STRING$, FOR, LOC, and STATIC must be cleanly rejected by sema (exit 1)
/// rather than reaching codegen and panicking (exit 101).
#[test]
fn test_sema_rejects_type_errors_that_formerly_panicked_codegen() {
    let cases = [
        // MID$ statement
        "A$ = \"abc\"\nMID$(A$, \"x\") = \"z\"\n",
        "A$ = \"abc\"\nMID$(A$, 1, \"x\") = \"z\"\n",
        "A$ = \"abc\"\nMID$(A$, 1) = 42\n",
        "N% = 1\nMID$(N%, 1) = \"a\"\n",
        "DIM A$(3)\nMID$(A$(\"bad\"), 1) = \"a\"\n",
        // FieldAssign and indexed Expr::Field
        "TYPE P\nX AS INTEGER\nS AS STRING * 4\nEND TYPE\nDIM A AS P\nA.X = \"hi\"\n",
        "TYPE P\nX AS INTEGER\nS AS STRING * 4\nEND TYPE\nDIM A AS P\nA.S = 42\n",
        "TYPE P\nX AS INTEGER\nEND TYPE\nDIM R(2) AS P\nR(\"bad\").X = 1\n",
        "TYPE P\nX AS INTEGER\nEND TYPE\nDIM R(2) AS P\nPRINT R(\"bad\").X\n",
        // Control flow, DIM, I/O, Unary numeric requirements
        "IF \"a\" THEN PRINT 1\n",
        "WHILE \"a\"\nWEND\n",
        "DO WHILE \"a\"\nLOOP\n",
        "L:\nON \"a\" GOTO L\n",
        "L:\nON \"a\" GOSUB L\n",
        "DIM A(\"a\")\n",
        "DIM A(1)\nREDIM A(\"a\")\n",
        "OPEN \"x\" FOR RANDOM AS #1\nFIELD #1, \"a\" AS F$\n",
        "OPEN \"x\" FOR RANDOM AS #1\nGET #1, \"a\"\n",
        "OPEN \"x\" FOR RANDOM AS #1\nLOCK #1, \"a\"\n",
        "PRINT -\"a\"\n",
        "PRINT NOT \"a\"\n",
        // SELECT CASE type mismatch
        "SELECT CASE 1\nCASE \"a\"\nEND SELECT\n",
        "SELECT CASE \"a\"\nCASE 1\nEND SELECT\n",
        // STRING$ first argument must be numeric
        "PRINT STRING$(\"a\", 65)\n",
        // FOR control variable declared AS STRING or TYPE
        "DIM S AS STRING\nFOR S = 1 TO 3\nNEXT\n",
        "TYPE P\nX AS INTEGER\nEND TYPE\nDIM A AS P\nFOR A = 1 TO 3\nNEXT\n",
        // LOC compile-time file number range check
        "PRINT LOC(99)\n",
        // STATIC with undefined TYPE
        "SUB S\nSTATIC X AS NoSuchType\nEND SUB\n",
    ];
    for src in cases {
        let err = compile_only(src).unwrap_err();
        assert!(
            err.is_clean_rejection(),
            "expected clean rejection (exit 1), got {:?}:\n{src}\nstderr: {}",
            err.exit_code,
            err.stderr
        );
    }
}

/// Review finding #2: `FIELD` binds a variable-length string window into the
/// record buffer; fixed-length strings (`AS STRING * n`) and `TYPE` fields
/// must be rejected cleanly so GET/PUT cannot read/write past the window.
#[test]
fn test_field_rejects_fixed_length_strings() {
    let cases = [
        "DIM S AS STRING * 10\nOPEN \"x.dat\" FOR RANDOM AS #1 LEN = 8\nFIELD #1, 4 AS S\n",
        "TYPE R\n  F AS STRING * 10\nEND TYPE\nDIM X AS R\nOPEN \"x.dat\" FOR RANDOM AS #1 LEN = 8\nFIELD #1, 4 AS X.F\n",
    ];
    for src in cases {
        let err = compile_only(src).unwrap_err();
        assert!(
            err.is_clean_rejection(),
            "expected clean rejection:\n{src}\nstderr: {}",
            err.stderr
        );
        assert!(
            err.contains("variable-length"),
            "expected variable-length diagnostic, got: {}",
            err.stderr
        );
    }
}
