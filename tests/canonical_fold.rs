use atto_rust::{evaluate_args, compile_args};

#[test]
fn canonical_fold_header_preserves_checked_semantics() {
    let baseline = "pub fnc main(n: int, m: int): int { return n * 2 + m; }";
    for source in [
        "pub fnc main(int n, int m): int { return n * 2 + m; }",
        "pub fnc main(int n, int m) -> int { return n * 2 + m; }",
        baseline,
    ] {
        assert_eq!(evaluate_args(source,&[11,3]).unwrap(),25);
        assert_eq!(evaluate_args(source,&[i64::MAX/2,1]).unwrap(),i64::MAX);
        assert!(evaluate_args(source,&[i64::MAX,1]).is_err());
        assert!(evaluate_args(source,&[i64::MAX/2,2]).is_err());
        assert!(evaluate_args(source,&[11]).is_err());
        assert_eq!(compile_args(source,&[11,3]).unwrap(),compile_args(baseline,&[11,3]).unwrap());
    }
}

#[test]
fn canonical_fold_rejects_invalid_headers() {
    for params in ["int n, int n", "int n: int, int m", "int return, int m", "int n, m", "int n, int m,"] {
        let source = format!("pub fnc main({params}): int {{ return 1; }}");
        assert!(evaluate_args(&source,&[1,2]).is_err(),"{params}");
    }
}
