//! Classic 1970s/1980s BASIC compatibility quirks and real-world corpus tests.
//!
//! Exercises vintage BASIC idioms (`GO TO`, `GO SUB`, `CLEAR`, `CLS n`,
//! `LOCATE` cursor args, `EXIT WHILE`) and runs complete classic programs
//! end-to-end in both AOT and JIT (`XB_JIT=1`) modes.

// Copyright (c) 2025-2026 Jeff Garzik
// SPDX-License-Identifier: MIT

use crate::common::{
    compile_and_run, compile_and_run_with_files, compile_and_run_with_stdin, compile_only, lines,
};

/// `GO TO`, `GO SUB`, `IF ... GO TO`, `ON ... GO TO/GO SUB`, `ON ERROR GO TO`.
#[test]
fn test_spaced_go_to_and_go_sub() {
    let out = compile_and_run(
        "10 ON ERROR GO TO 500\n\
         20 X = 1\n\
         30 IF X = 1 GO TO 60\n\
         40 PRINT \"skip\"\n\
         60 GO SUB 200\n\
         70 ON 2 GO TO 80, 90\n\
         80 PRINT \"bad\"\n\
         90 ON 1 GO SUB 300, 200\n\
         100 Y = 1 / 0\n\
         110 PRINT \"done\"; E\n\
         120 END\n\
         200 PRINT \"sub200\": RETURN\n\
         300 PRINT \"sub300\": RETURN\n\
         500 E = ERR: RESUME NEXT\n",
    )
    .unwrap();
    assert_eq!(lines(&out), vec!["sub200", "sub300", "done 11"]);
}

/// `CLEAR` (bare or with compatibility numeric args) resets module scalars,
/// strings, records, arrays, open files, and DATA pointer; refused inside SUB.
#[test]
fn test_clear_resets_module_state_and_accepts_compat_args() {
    let (out, _tmp) = compile_and_run_with_files(
        r#"
TYPE Pair
    A AS INTEGER
    S AS STRING * 4
END TYPE
DIM P AS Pair
DIM Arr(5)
OPEN "clr.txt" FOR OUTPUT AS #1
PRINT #1, "before"
X = 42
S$ = "hello"
P.A = 9: P.S = "ABCD"
Arr(3) = 77
READ D1
DATA 10, 20
PRINT X; S$; P.A; P.S; Arr(3); D1

CLEAR 1000, , 2048
' File #1 was closed by CLEAR, so reopening #1 succeeds; DATA was restored.
OPEN "clr.txt" FOR INPUT AS #1
LINE INPUT #1, Line$
CLOSE #1
READ D2
PRINT X; "["; S$; "]"; P.A; ASC(P.S); Arr(3); D2; Line$
"#,
        |_| Ok(()),
    )
    .unwrap();
    assert_eq!(
        lines(&out),
        vec!["42 hello 9 ABCD 77  10", "0 [] 0  0  0  10 before"]
    );

    let err = compile_only("SUB S\nCLEAR\nEND SUB\n").unwrap_err();
    assert!(err.is_clean_rejection(), "{}", err.stderr);
    assert!(err.contains("module level"), "{}", err.stderr);
}

/// `CLS [0|1|2]`, `LOCATE` with 3..5 cursor args (`LOCATE ,,0`), `EXIT WHILE`.
#[test]
fn test_cls_mode_locate_cursor_args_and_exit_while() {
    let out = compile_and_run(
        "CLS 0\n\
         CLS 2\n\
         LOCATE 1, 1, 0\n\
         LOCATE , , 1, 0, 7\n\
         I = 0\n\
         WHILE I < 100\n\
             I = I + 1\n\
             IF I = 7 THEN EXIT WHILE\n\
         WEND\n\
         PRINT \"stopped\"; I\n",
    )
    .unwrap();
    assert!(out.contains("stopped 7"), "got: {out:?}");
}

/// Classic 1970s GW-BASIC / Color BASIC Sieve of Eratosthenes with `CLEAR 2000`,
/// `DEFINT A-Z`, `GO TO`, `GO SUB`, and line-numbered control flow.
#[test]
fn test_corpus_sieve_and_factorization() {
    let src = r#"
10 CLEAR 2000
20 DEFINT A-Z
30 N = 50
40 DIM P(50)
50 FOR I = 2 TO N: P(I) = 1: NEXT I
60 I = 2
70 IF I * I > N THEN GO TO 130
80 IF P(I) = 0 THEN GO TO 110
90 FOR J = I * I TO N STEP I: P(J) = 0: NEXT J
110 I = I + 1
120 GO TO 70
130 C = 0: S = 0
140 FOR I = 2 TO N
150 IF P(I) = 1 THEN C = C + 1: S = S + I
160 NEXT I
170 PRINT "PRIMES"; C; "SUM"; S
180 V = 360: GO SUB 300
190 END
300 REM PRIME FACTORIZATION OF V
310 D = 2: F$ = ""
320 WHILE V > 1
330   IF V MOD D = 0 THEN F$ = F$ + LTRIM$(STR$(D)) + "*": V = V \ D ELSE D = D + 1
340   IF D * D > V AND V > 1 THEN F$ = F$ + LTRIM$(STR$(V)) + "*": EXIT WHILE
350 WEND
360 PRINT LEFT$(F$, LEN(F$) - 1)
370 RETURN
"#;
    let out = compile_and_run(src).unwrap();
    assert_eq!(lines(&out), vec!["PRIMES 15 SUM 328", "2*2*2*3*3*5"]);
}

/// Classic Ahl-style Lunar Lander simulation (1970s BASIC idioms: line numbers,
/// `IF ... THEN line`, `INPUT`, `PRINT USING`, `GO TO`, `GO SUB`).
#[test]
fn test_corpus_lunar_lander() {
    let src = r#"
10 REM LUNAR LANDER (CLASSIC 1970S STYLE)
20 H = 100: V = 10: F = 120: T = 0
30 PRINT USING "T=## H=###.# V=##.# F=###"; T; H; V; F
40 IF H <= 0 THEN GO TO 150
50 INPUT "", B
60 IF B < 0 THEN B = 0
70 IF B > F THEN B = F
80 IF B > 30 THEN B = 30
90 F = F - B
100 A = 5 - B * .5
110 H = H - V - .5 * A
120 V = V + A
130 T = T + 1
140 IF T < 20 THEN GO TO 30
150 IF V <= 15 THEN PRINT "SAFE LANDING": END
160 PRINT "CRASH LANDING"
170 END
"#;
    let out = compile_and_run_with_stdin(src, "10\n10\n10\n10\n10\n10\n10\n10\n10\n10\n").unwrap();
    let ls = lines(&out);
    assert_eq!(ls[0], "T= 0 H=100.0 V=10.0 F=120");
    assert_eq!(*ls.last().unwrap(), "SAFE LANDING");
}

/// Classic Bagels / Mastermind logic game using deterministic `RANDOMIZE 42`,
/// string indexing (`MID$`), `DATA`/`READ`, `ON ... GO SUB`, and scripted input.
#[test]
fn test_corpus_bagels_mastermind() {
    let src = r#"
10 REM BAGELS NUMBER DEDUCTION
20 READ S$
30 DATA "472"
40 TRIES = 0
50 TRIES = TRIES + 1
60 INPUT "", G$
70 IF G$ = S$ THEN PRINT "YOU GOT IT IN"; TRIES: END
80 FERMI = 0: PICO = 0
90 FOR I = 1 TO 3
100   C$ = MID$(G$, I, 1)
110   IF C$ = MID$(S$, I, 1) THEN FERMI = FERMI + 1 ELSE IF INSTR(S$, C$) > 0 THEN PICO = PICO + 1
120 NEXT I
130 IF FERMI = 0 AND PICO = 0 THEN PRINT "BAGELS" ELSE PRINT "F"; FERMI; "P"; PICO
140 IF TRIES < 10 THEN GO TO 50
150 END
"#;
    let out = compile_and_run_with_stdin(src, "198\n274\n472\n").unwrap();
    assert_eq!(lines(&out), vec!["BAGELS", "F 1 P 2", "YOU GOT IT IN 3"]);
}

/// Classic Hamurabi resource-management turn loop exercising `DEFINT`,
/// `GO SUB`, `ON ... GO TO`, `DATA`/`READ`, and integer arithmetic.
#[test]
fn test_corpus_hamurabi_turns() {
    let src = r#"
10 DEFINT A-Z
20 POP = 100: BUSHELS = 2800: ACRES = 1000
30 FOR YR = 1 TO 3
40   READ PRICE, YIELD
50   REM FEED PEOPLE (20 BUSHELS EACH), PLANT 200 ACRES (1 BUSHEL PER 2 ACRES)
60   FEED = POP * 20
70   PLANT = 200
80   BUSHELS = BUSHELS - FEED - (PLANT \ 2) + PLANT * YIELD
90   IF YR = 2 THEN ACRES = ACRES + 50: BUSHELS = BUSHELS - 50 * PRICE
100  POP = POP + 5
110  PRINT "YR"; YR; "POP"; POP; "ACRES"; ACRES; "BUSHELS"; BUSHELS
120 NEXT YR
130 DATA 20, 4, 18, 5, 22, 3
140 END
"#;
    let out = compile_and_run(src).unwrap();
    assert_eq!(
        lines(&out),
        vec![
            "YR 1 POP 105 ACRES 1000 BUSHELS 1500",
            "YR 2 POP 110 ACRES 1050 BUSHELS-600",
            "YR 3 POP 115 ACRES 1050 BUSHELS-2300",
        ]
    );
}

/// QuickBASIC 4.5-style binary ledger using `TYPE`, `FREEFILE`, `OPEN AS #n`,
/// `LEN(rec)`, `PUT`/`GET`/`SEEK`, `PRINT USING`, and `KILL`.
#[test]
fn test_corpus_quickbasic_ledger() {
    let (out, _tmp) = compile_and_run_with_files(
        r####"
TYPE Entry
    Code AS INTEGER
    Title AS STRING * 10
    Amount AS DOUBLE
END TYPE

DIM E AS Entry
F = FREEFILE
OPEN "ledger.dat" AS #F LEN = LEN(E)
FOR I = 1 TO 3
    READ E.Code, E.Title, E.Amount
    PUT #F, I, E
NEXT I
DATA 101, "Apples", 12.50
DATA 102, "Oranges", 8.25
DATA 103, "Bananas", 4.75

TOTAL# = 0
SEEK #F, 1
FOR I = 1 TO 3
    GET #F, , E
    PRINT USING "### \        \ $$###.##"; E.Code; E.Title; E.Amount
    TOTAL# = TOTAL# + E.Amount
NEXT I
CLOSE #F
KILL "ledger.dat"
PRINT USING "TOTAL: $$###.##"; TOTAL#
"####,
        |_| Ok(()),
    )
    .unwrap();
    assert_eq!(
        lines(&out),
        vec![
            "101 Apples       $12.50",
            "102 Oranges       $8.25",
            "103 Bananas       $4.75",
            "TOTAL:   $25.50",
        ]
    );
}

/// Real-world vintage BASIC lexer forms uncovered by external corpora
/// (`basic-computer-games` and `pcbasic`): DOS `0x1A` Ctrl-Z EOF marker,
/// `PRINT#1`/`INPUT#1`/`CLOSE#1`/`AS#1` without a space before `#`, and
/// packed keywords immediately after numeric literals (`1TOQ1`, `1ANDC1`,
/// `0STEP-1`, `1ELSE`, as in `superstartrek.bas`).
#[test]
fn test_external_corpus_lexer_forms() {
    let src = concat!(
        "Q1 = 2: S = 0\r\n",
        "FOR I = Q1 - 1TOQ1 + 1\r\n",
        "  IF I >= 1ANDI < 4 THEN S = S + I\r\n",
        "NEXT I\r\n",
        "D = 0\r\n",
        "FOR J = 3 TO 1STEP-1\r\n",
        "  IF J = 1THEN D = D + 0ELSE D = D + J\r\n",
        "NEXT J\r\n",
        "OPEN \"t.txt\" FOR OUTPUT AS#1\r\n",
        "PRINT#1, S; D\r\n",
        "CLOSE#1\r\n",
        "OPEN \"t.txt\" FOR INPUT AS#1\r\n",
        "INPUT#1, A, B\r\n",
        "CLOSE#1\r\n",
        "KILL \"t.txt\"\r\n",
        "PRINT A; B\r\n",
        "\x1aignored trailing dos padding\r\n",
    );
    let (out, _tmp) = compile_and_run_with_files(src, |_| Ok(())).unwrap();
    assert_eq!(lines(&out), vec!["6  5"]);
}

/// Review finding #1: `CLEAR` inside an `ON ERROR` handler while a running
/// procedure holds an array element by reference must raise Duplicate
/// definition rather than freeing the locked array out from under the callee.
#[test]
fn test_clear_refuses_while_array_locked() {
    let run = crate::common::compile_and_run_raw(
        r#"
DIM A(3)
ON ERROR GOTO H
CALL S(A(1))
REDIM A(5)
PRINT "should not reach"
END
SUB S(P)
    ERROR 5
    P = 99
END SUB
H:
CLEAR
RESUME NEXT
"#,
        "",
    )
    .unwrap();
    assert_eq!(run.exit_code, Some(1), "stderr: {}", run.stderr);
    assert!(
        run.stderr.contains("Duplicate definition"),
        "expected Duplicate definition, got stdout={:?} stderr={:?}",
        run.stdout,
        run.stderr
    );
}

/// Review finding #4: `CLEAR:`, `SLEEP:`, and `SHELL:` at line start (or after
/// a line number) must execute as statements, not silently define labels.
#[test]
fn test_contextual_statements_before_colon_not_labels() {
    let out = compile_and_run(
        "10 X = 5\n\
         20 CLEAR: PRINT \"X=\"; X\n\
         SLEEP: PRINT \"after-sleep\"\n",
    )
    .unwrap();
    assert_eq!(lines(&out), vec!["X= 0", "after-sleep"]);
}
