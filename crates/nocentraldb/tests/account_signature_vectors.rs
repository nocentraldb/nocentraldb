//! `verify_account_signature` against RFC 0003's vectors of the account
//! signature (RFC 0003, "Account signature"; NOC-862), which
//! docs/rfc/vectors/account-signature/generate.py writes with independent
//! libraries. The TypeScript SDK checks the same file, so a signature that
//! verifies in one SDK verifies in the other.

use nocentraldb::verify_account_signature;

const CASES: &str = include_str!("../../../docs/rfc/vectors/account-signature/cases.txt");

struct Case {
    name: String,
    identity: String,
    context: String,
    bytes: Vec<u8>,
    signature: Vec<u8>,
    /// The number of the statement that signed, or `None` when the
    /// signature does not verify.
    number: Option<u64>,
}

fn hex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect()
}

/// A context as the file writes it: `<N x a>` is N letters a.
fn context(text: &str) -> String {
    match text.strip_prefix('<').and_then(|t| t.strip_suffix(" x a>")) {
        Some(n) => "a".repeat(n.parse().unwrap()),
        None => text.to_owned(),
    }
}

fn cases() -> Vec<Case> {
    CASES
        .split("\n\n")
        .map(|block| {
            let field = |name: &str| {
                block
                    .lines()
                    .find_map(|line| line.strip_prefix(&format!("{name} ")))
                    .unwrap_or_else(|| panic!("{name} in {block}"))
                    .to_owned()
            };
            Case {
                name: field("case"),
                identity: field("identity"),
                context: context(&field("context")),
                bytes: hex(&field("bytes")),
                signature: hex(&field("signature")),
                number: match field("number").as_str() {
                    "none" => None,
                    n => Some(n.parse().unwrap()),
                },
            }
        })
        .collect()
}

#[test]
fn every_case_answers_the_number_the_vectors_say() {
    let cases = cases();
    assert_eq!(cases.len(), 20);
    for case in cases {
        assert_eq!(
            verify_account_signature(&case.identity, &case.context, &case.bytes, &case.signature),
            case.number,
            "case {}",
            case.name
        );
    }
}
