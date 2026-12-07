use super::*;

#[test]
fn test_bounded_drain_keeps_the_head_within_the_byte_limit() {
    let text = new_text();
    let output = vec![b'a'; MAX_DIAGNOSTIC_BYTES + 10];

    append(&text, &output);

    let kept = super::text(&text);
    assert_eq!(kept.len(), MAX_DIAGNOSTIC_BYTES);
    assert!(
        kept.chars().all(|character| character == 'a'),
        "the drain keeps the first bytes"
    );
}

#[test]
fn test_bounded_drain_never_splits_a_decoded_character() {
    let text = new_text();

    append(&text, "€".repeat(MAX_DIAGNOSTIC_BYTES).as_bytes());

    let kept = super::text(&text);
    assert!(kept.len() <= MAX_DIAGNOSTIC_BYTES);
    assert!(
        kept.chars().all(|character| character == '€'),
        "a truncated chunk ends on a character boundary"
    );
    assert!(
        kept.len() < MAX_DIAGNOSTIC_BYTES,
        "the last three-byte character does not fit the remaining bytes"
    );
}

#[test]
fn test_character_split_across_reads_is_decoded_whole() {
    let text = new_text();
    let euro = "€".as_bytes();

    append(&text, &euro[..1]);
    append(&text, &euro[1..]);

    assert_eq!(
        super::text(&text),
        "€",
        "a multi-byte character split across reads stays whole"
    );
}

#[test]
fn test_malformed_byte_keeps_the_diagnostics_after_it() {
    let text = new_text();

    append(&text, &[b'a', 0xff, b'b']);

    assert_eq!(
        super::text(&text),
        "a\u{FFFD}b",
        "a malformed byte must not drop the rest of the diagnostics"
    );
}
