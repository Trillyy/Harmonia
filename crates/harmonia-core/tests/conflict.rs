//! Lettura e risoluzione dei blocchi di conflitto.

#![allow(clippy::unwrap_used)]

use harmonia_core::conflict::{Choice, Segment, conflict_count, has_markers, parse, resolve};

const TEXT: &str = "inizio\n<<<<<<< HEAD\nnostra 1\nnostra 2\n=======\nloro\n>>>>>>> feature/x\nmezzo\n<<<<<<< HEAD\na\n||||||| base\nb\n=======\nc\n>>>>>>> feature/x\nfine";

#[test]
fn parses_blocks_labels_and_diff3_base() {
    let s = parse(TEXT).unwrap();
    assert_eq!(s.len(), 5);
    assert_eq!(conflict_count(&s), 2);
    let Segment::Conflict(first) = &s[1] else { panic!() };
    assert_eq!(
        (first.ours_label.as_str(), first.theirs_label.as_str()),
        ("HEAD", "feature/x")
    );
    assert_eq!(
        (first.ours.as_str(), first.theirs.as_str(), first.base.as_deref()),
        ("nostra 1\nnostra 2\n", "loro\n", None)
    );
    let Segment::Conflict(second) = &s[3] else {
        panic!()
    };
    assert_eq!(second.base.as_deref(), Some("b\n"));
    assert_eq!(s[4], Segment::Common("fine".into()));
    assert!(has_markers(TEXT));
}

#[test]
fn resolves_with_each_choice_and_requires_all_choices() {
    let s = parse(TEXT).unwrap();
    assert_eq!(
        resolve(&s, &[Some(Choice::Ours), Some(Choice::Theirs)]).unwrap(),
        "inizio\nnostra 1\nnostra 2\nmezzo\nc\nfine"
    );
    assert_eq!(
        resolve(&s, &[Some(Choice::OursThenTheirs), Some(Choice::TheirsThenOurs)]).unwrap(),
        "inizio\nnostra 1\nnostra 2\nloro\nmezzo\nc\na\nfine"
    );
    assert!(
        resolve(&s, &[Some(Choice::Ours), None]).is_none(),
        "blocco senza scelta"
    );
    assert!(resolve(&s, &[Some(Choice::Ours)]).is_none());
    let out = resolve(&s, &[Some(Choice::Ours), Some(Choice::Ours)]).unwrap();
    assert!(!has_markers(&out));
}

#[test]
fn keeps_crlf_and_rejects_malformed_markers() {
    let crlf = "x\r\n<<<<<<< HEAD\r\nn\r\n=======\r\nl\r\n>>>>>>> b\r\ny\r\n";
    let s = parse(crlf).unwrap();
    assert_eq!(resolve(&s, &[Some(Choice::Theirs)]).unwrap(), "x\r\nl\r\ny\r\n");

    for bad in [
        "<<<<<<< HEAD\nx\n",                             // non chiuso
        "a\n=======\nb\n",                               // separatore fuori blocco
        "<<<<<<< HEAD\nx\n>>>>>>> b\n",                  // manca =======
        "<<<<<<< HEAD\n<<<<<<< X\n=======\n>>>>>>> b\n", // annidato
    ] {
        assert!(parse(bad).is_err(), "{bad:?}");
    }
    // Righe simili ai marcatori ma non marcatori: testo normale.
    let lookalike = "<<<<<<<<< troppi\n======== otto\n";
    assert_eq!(parse(lookalike).unwrap(), vec![Segment::Common(lookalike.into())]);
    assert!(!has_markers("nessun conflitto\n"));
}
