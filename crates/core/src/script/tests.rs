use super::*;

fn run(text: &str, bold: bool, italic: bool) -> Run {
    Run { text: text.into(), bold, italic }
}
fn line(runs: Vec<Run>) -> Item {
    Item::Line(Line { page: 1, runs, centered: false, joins: false })
}
fn plain(t: &str) -> Run {
    run(t, false, false)
}
fn b(t: &str) -> Run {
    run(t, true, false)
}
fn i(t: &str) -> Run {
    run(t, false, true)
}

#[test]
fn headings() {
    assert_eq!(heading("ACT ONE"), Some((BlockKind::Act, None)));
    assert_eq!(heading("Act Two"), Some((BlockKind::Act, None)));
    assert_eq!(heading("SCENE 12"), Some((BlockKind::Scene, Some(12))));
    assert_eq!(heading("Scene one"), None);
    assert_eq!(heading("Song #4 Three Days to the Fair"), Some((BlockKind::Song, Some(4))));
    assert_eq!(heading("SONG #20 WHEN"), Some((BlockKind::Song, Some(20))));
    assert_eq!(heading("Underscore Song #8 Market Bells"), Some((BlockKind::Underscore, Some(8))));
    assert_eq!(heading("UnderscoreSong #30 Finale"), Some((BlockKind::Underscore, Some(30))));
    assert_eq!(heading("Song of the sea"), None);
}

#[test]
fn speaker_labels() {
    let l = |runs| Line { page: 1, runs, centered: false, joins: false };
    let (n, note, rest) = speaker_label(&l(vec![b("Ruby: ")])).unwrap();
    assert_eq!((n.as_str(), note.as_str(), rest.len()), ("Ruby", "", 0));
    // Bold name, colon in the regular font, speech on the same line.
    let (n, _, rest) = speaker_label(&l(vec![b("Walt"), plain(": It's late")])).unwrap();
    assert_eq!(n, "Walt");
    assert_eq!(tidy(&rest[0].text), "It's late");
    // An italic note between the name and the colon.
    let (n, note, _) = speaker_label(&l(vec![b("Marigold "), i("(to the audience)"), b(":")])).unwrap();
    assert_eq!((n.as_str(), note.as_str()), ("Marigold", "(to the audience)"));
    // A direction after the label is not part of it.
    let (n, note, rest) = speaker_label(&l(vec![b("Ruby: "), i("(re-entering)")])).unwrap();
    assert_eq!((n.as_str(), note.as_str()), ("Ruby", ""));
    assert!(rest[0].italic);
    // Not labels.
    assert!(speaker_label(&l(vec![plain("Ruby: hello")])).is_none());
    assert!(speaker_label(&l(vec![b("Song #2: Jazz")])).is_none());
}

#[test]
fn parses_kinds_speakers_and_title_page() {
    let s = parse(vec![
        line(vec![b("A NEW MUSICAL")]),
        line(vec![b("ACT ONE")]),
        line(vec![b("SCENE 1")]),
        line(vec![i("A bakery.")]),
        line(vec![plain("A small town, at dawn.")]),
        line(vec![b("Song #2 Flour"), i(" (ovens glow)")]),
        line(vec![b("Marigold:")]),
        line(vec![plain("ROLLING OUT THE DAY,")]),
        Item::Line(Line { page: 1, runs: vec![plain("AND WHISTLING.")], centered: false, joins: true }),
        line(vec![b("Otto:"), plain(" Sorry."), i(" (He drops a tray.)")]),
        Item::Line(Line { page: 1, runs: vec![b("Blackout:")], centered: true, joins: false }),
    ]);
    let got: Vec<(BlockKind, Option<&str>, &str, Option<u32>)> =
        s.blocks.iter().map(|b| (b.kind, b.speaker.as_deref(), b.text.as_str(), b.number)).collect();
    use BlockKind::*;
    assert_eq!(
        got,
        vec![
            (Title, None, "A NEW MUSICAL", None),
            (Act, None, "ACT ONE", None),
            (Scene, None, "SCENE 1", Some(1)),
            (Direction, None, "A bakery.", None),
            // Nobody speaks it, so it describes the scene.
            (Direction, None, "A small town, at dawn.", None),
            (Song, None, "Song #2 Flour", Some(2)),
            (Direction, None, "(ovens glow)", None),
            (Lyric, Some("Marigold"), "ROLLING OUT THE DAY,\nAND WHISTLING.", None),
            (Dialogue, Some("Otto"), "Sorry.", None),
            (Direction, None, "(He drops a tray.)", None),
            (Transition, None, "Blackout", None),
        ]
    );
    assert_eq!(s.title, "A NEW MUSICAL");
    let ids: Vec<u32> = s.blocks.iter().map(|b| b.id).collect();
    assert_eq!(ids, (1..=11).collect::<Vec<_>>());
}

#[test]
fn contd_is_not_part_of_the_name() {
    let s = parse(vec![
        line(vec![b("SCENE 1")]),
        line(vec![b("RUBY [cont’d]:"), plain(" Where was I?")]),
        line(vec![b("Ruby (CONT'D):"), plain(" Oh yes.")]),
    ]);
    assert_eq!(s.blocks[1].speaker.as_deref(), Some("RUBY"));
    assert_eq!(s.blocks[2].speaker.as_deref(), Some("Ruby"));
}

#[test]
fn wrapped_label_and_lone_bold_line() {
    let s = parse(vec![
        line(vec![b("SCENE 1")]),
        line(vec![b("Bakers and Bell Ringers with Clara "), run("(bakers", true, true)]),
        line(vec![run("for short)", true, true), b(":")]),
        line(vec![plain("WHO RANG THE BELL?")]),
        line(vec![b("In the dark")]),
        line(vec![plain("(silence)")]),
    ]);
    let b2 = &s.blocks[1];
    assert_eq!((b2.kind, b2.text.as_str()), (BlockKind::Direction, "(bakers for short)"));
    assert_eq!(s.blocks[2].speaker.as_deref(), Some("Bakers and Bell Ringers with Clara"));
    // A bold line that names no one is kept, not lost.
    assert_eq!((s.blocks[3].kind, s.blocks[3].text.as_str()), (BlockKind::Transition, "In the dark"));
}

#[test]
fn side_by_side_sections_keep_their_singers() {
    let col = |runs| Line { page: 1, runs, centered: false, joins: false };
    let s = parse(vec![
        line(vec![b("SCENE 1")]),
        Item::Columns {
            left: vec![col(vec![b("Hazel:")]), col(vec![plain("THE OVEN'S TOO HOT,")])],
            right: vec![col(vec![b("Basil:")]), col(vec![plain("And I said it was fine!")])],
            continues: false,
        },
        // Carried on at the top of the next page, without labels.
        Item::Columns {
            left: vec![col(vec![plain("I CAN'T STAND THAT SAP!")])],
            right: vec![col(vec![plain("Boy, what a sap I was.")])],
            continues: true,
        },
        line(vec![plain("He walks out.")]),
    ]);
    let got: Vec<(Option<&str>, Option<u32>)> = s.blocks[1..].iter().map(|b| (b.speaker.as_deref(), b.parallel)).collect();
    assert_eq!(
        got,
        vec![
            (Some("Hazel"), Some(1)),
            (Some("Basil"), Some(1)),
            (Some("Hazel"), Some(1)),
            (Some("Basil"), Some(1)),
            // Full-width text after the section continues the right-hand speaker.
            (Some("Basil"), None),
        ]
    );
    let columns: Vec<u8> = s.blocks[1..].iter().map(|b| b.column).collect();
    assert_eq!(columns, vec![0, 1, 0, 1, 0]);
}

#[test]
fn characters_merge_spellings_and_split_groups() {
    let s = parse(vec![
        line(vec![b("SCENE 1")]),
        line(vec![b("Ivy, Rose and Pearl:")]),
        line(vec![plain("Flour.")]),
        line(vec![b("IVY:")]),
        line(vec![plain("Sugar.")]),
        line(vec![b("Ivy:")]),
        line(vec![plain("Butter.")]),
        line(vec![b("Felix (as Hazel):")]),
        line(vec![plain("Salt.")]),
    ]);
    let c: Vec<(String, usize)> = s.characters().into_iter().map(|c| (c.name, c.blocks)).collect();
    assert_eq!(c[0], ("Ivy".to_string(), 3));
    assert!(c.contains(&("Rose".to_string(), 1)));
    assert!(c.contains(&("Ivy, Rose and Pearl".to_string(), 1)));
    assert!(c.contains(&("Felix".to_string(), 1)));
    assert_eq!(split_names("Clara and River Town Singers"), vec!["Clara", "River Town Singers"]);
}

#[test]
fn round_trips_as_json() {
    let s = parse(vec![line(vec![b("SCENE 3")]), line(vec![b("Otto:"), plain(" Hi.")])]);
    let json = serde_json::to_string(&s).unwrap();
    assert!(json.contains(r#""kind":"scene""#));
    assert!(!json.contains("parallel"), "empty fields are left out: {json}");
    let back: Script = serde_json::from_str(&json).unwrap();
    assert_eq!(back, s);
}

/// The example script in docs/examples, as PDF and as Word: both must read the same.
#[cfg(feature = "script-import")]
mod files {
    use super::*;

    fn example(ext: &str) -> Script {
        let path = format!("{}/../../docs/examples/example-script.{ext}", env!("CARGO_MANIFEST_DIR"));
        import(&format!("example-script.{ext}"), std::fs::read(path).unwrap()).unwrap()
    }

    fn summary(s: &Script) -> Vec<String> {
        s.blocks
            .iter()
            .map(|b| {
                let who = b.speaker.as_deref().map(|w| format!(" [{w}]")).unwrap_or_default();
                let par = b.parallel.map(|p| format!(" ‖{p}")).unwrap_or_default();
                let first = b.text.lines().next().unwrap_or("");
                format!("{:?}{who}{par} {first}", b.kind)
            })
            .collect()
    }

    const EXPECTED: &[&str] = &[
        "Title MIDNIGHT AT THE MARIGOLD BAKERY",
        "Title An example script for Theater Show View",
        "Title (a fictional musical)",
        "Act ACT ONE",
        "Scene SCENE 1",
        "Direction The Marigold Bakery, in a small river town. Four in the morning.",
        "Song Song #1 Overture",
        "Direction (ovens glow in the dark)",
        "Dialogue [Marigold] Otto! The bread won't bake itself.",
        "Dialogue [Otto] It might, if you asked it nicely.",
        "Direction (to the audience)",
        "Dialogue [Marigold] Every town has one person who is awake before the birds. Here, that person is me.",
        "Song Song #2 Flour on My Hands",
        "Lyric [Marigold] BEFORE THE SUN HAS FOUND THE STREET,",
        "Lyric [Otto] SHE'S GOT A RECIPE FOR EVERYTHING,",
        "Lyric [Marigold] AND FLOUR ON MY HANDS, AND HONEY IN MY HEART!",
        "Direction (offstage, waking up)",
        "Lyric [Townsfolk] WHO IS BAKING SO EARLY?",
        "Direction (Otto drops a tray of rolls. Everyone freezes.)",
        "Dialogue [Otto] Sorry.",
        "Transition Blackout, scene change",
        "Scene SCENE 2",
        "Direction The town square, the same morning.",
        "Underscore Underscore Song #3 Market Bells",
        "Dialogue [Mayor Pennywhistle] Citizens! The Harvest Fair is in three days, and this year the judge is coming all the way from the city.",
        "Dialogue [Townsfolk] The city!",
        "Direction (to Marigold)",
        "Dialogue [Mayor Pennywhistle] I trust the Marigold Bakery will enter?",
        "Dialogue [Marigold] We'll enter. And we'll win.",
        "Dialogue [Otto] We'll need a bigger oven.",
        "Song Song #4 Three Days to the Fair",
        "Direction (Marigold and Otto sing at the same time as the Mayor and the Townsfolk.)",
        "Lyric [Marigold and Otto] ‖1 THREE DAYS, THREE DAYS,",
        "Lyric [Mayor Pennywhistle, Townsfolk] ‖1 BRING YOUR BEST!",
        "Lyric [All] THREE DAYS TO THE FAIR!",
        "Direction (The bells ring. The crowd scatters in every direction.)",
        "Transition Lighting shift, focus on the bakery window",
        "Dialogue [Otto] Marigold? Where are you going?",
        "Dialogue [Marigold] To find the one thing no one in this town has ever tasted.",
        "Act INTERMISSION",
    ];

    #[test]
    fn example_pdf() {
        let s = example("pdf");
        assert_eq!(summary(&s), EXPECTED);
        assert_eq!(s.title, "MIDNIGHT AT THE MARIGOLD BAKERY");
        assert!(s.blocks.iter().filter(|b| b.kind != BlockKind::Title).all(|b| b.page >= 1));
        let lyric = s.blocks.iter().find(|b| b.parallel.is_some()).unwrap();
        assert_eq!(lyric.text.lines().count(), 4);
    }

    #[test]
    fn example_docx() {
        let s = example("docx");
        assert_eq!(summary(&s), EXPECTED);
    }

    /// The example with cue tags typed in (docs/examples/example-script-cue-tags.docx).
    #[test]
    fn example_with_cue_tags() {
        let path = format!("{}/../../docs/examples/example-script-cue-tags.docx", env!("CARGO_MANIFEST_DIR"));
        let s = import("example-script-cue-tags.docx", std::fs::read(path).unwrap()).unwrap();
        let tags: Vec<String> = s.tags.iter().map(|t| format!("{} {}", t.label, t.number)).collect();
        assert_eq!(tags, ["LX 1", "SQ 1", "LX 2", "SQ 2", "DA 1", "DB 1", "LX 3", "VX 1"]);
        assert!(s.blocks.iter().all(|b| !b.text.contains('{')), "no tag left in the text");
        let otto = s.blocks.iter().find(|b| b.text.starts_with("It might,")).unwrap();
        assert_eq!(otto.speaker.as_deref(), Some("Otto"));
        assert!(s.tags[3].standby && s.tags[3].title == "Tray crash");
        // The text reads as the untagged example does.
        let plain = example("docx");
        assert_eq!(s.blocks.len(), plain.blocks.len());
    }

    #[test]
    fn rejects_other_files() {
        assert!(import("notes.txt", b"hello".to_vec()).is_err());
        assert!(import("broken.pdf", b"not a pdf".to_vec()).is_err());
        assert!(import("broken.docx", b"not a zip".to_vec()).is_err());
    }

    /// A real licensed script, kept out of the repo. Run with
    /// SCRIPT_TEST_FILE=/path/to/script.pdf cargo test -p cueview-core --features script-import -- --ignored --nocapture
    #[test]
    #[ignore]
    fn local_script() {
        let Ok(path) = std::env::var("SCRIPT_TEST_FILE") else { return };
        let t = std::time::Instant::now();
        let s = import(&path, std::fs::read(&path).unwrap()).unwrap();
        let mut kinds = std::collections::BTreeMap::new();
        for b in &s.blocks {
            *kinds.entry(format!("{:?}", b.kind)).or_insert(0) += 1;
        }
        let songs: Vec<u32> = s.blocks.iter().filter(|b| matches!(b.kind, BlockKind::Song | BlockKind::Underscore)).filter_map(|b| b.number).collect();
        println!("{} blocks in {:?}: {kinds:?}", s.blocks.len(), t.elapsed());
        println!("songs {songs:?}");
        println!("parallel groups {}", s.blocks.iter().filter_map(|b| b.parallel).max().unwrap_or(0));
        println!("{} characters; top: {:?}", s.characters().len(), s.characters().iter().take(12).map(|c| format!("{} {}", c.name, c.blocks)).collect::<Vec<_>>());
        if let Ok(out) = std::env::var("SCRIPT_TEST_DUMP") {
            std::fs::write(out, serde_json::to_string_pretty(&s).unwrap()).unwrap();
        }
    }
}

/// Cue tags typed into a script survive the parser where people put them.
#[test]
fn cue_tags_through_the_parser() {
    let mut s = parse(vec![
        line(vec![b("SCENE 1")]),
        line(vec![b("AMOS: "), plain("She lied to me. {LX 12} She told me.")]),
        line(vec![b("ROXIE: "), plain("{SQ 4 standby: Slap | Mic off} Fred Casely?")]),
        line(vec![i("{DA 3: Scene change | Bring out the tables}")]),
        line(vec![plain("{DB 1: Fly out}")]),
        line(vec![i("(The wagon rolls off.)")]),
        line(vec![b("AMOS: "), plain("Gone.")]),
    ]);
    let tags = tags::take(&mut s);
    let lines: Vec<String> = s.blocks.iter().map(|b| format!("{:?} {} {}", b.kind, b.speaker.as_deref().unwrap_or("-"), b.text)).collect();
    assert_eq!(
        lines,
        [
            "Scene - SCENE 1",
            "Dialogue AMOS She lied to me. She told me.",
            "Dialogue ROXIE Fred Casely?",
            "Direction - (The wagon rolls off.)",
            "Dialogue AMOS Gone.",
        ]
    );
    let at: Vec<(String, u32)> = tags.iter().map(|t| (format!("{} {}", t.label, t.number), t.at)).collect();
    assert_eq!(at, [("LX 12".to_string(), 16), ("SQ 4".into(), 0), ("DA 3".into(), 0), ("DB 1".into(), 0)]);
    assert_eq!(tags[2].block_id, s.blocks[3].id, "tag-only lines go with the next line");
}
