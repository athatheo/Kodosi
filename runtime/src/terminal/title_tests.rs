use super::title_words;

#[test]
fn the_words_of_a_title_have_no_mark_and_nothing_hidden() {
    for mark in ["", "⠂ ", "✳  ", "[ ! ] ", "⣿ ✳ [ ! ] "] {
        assert_eq!(title_words(mark), None);
        for hidden in ['\u{202e}', '\u{7}', '\u{200b}', '\u{2028}', '\u{2066}'] {
            let title = format!("{mark}safe{hidden}txt.exe{hidden}");
            assert_eq!(title_words(&title).as_deref(), Some("safetxt.exe"));
        }
    }
    assert_eq!(
        title_words("[main] vim notes.md").as_deref(),
        Some("[main] vim notes.md")
    );
    for letter in ["a", "β", "界", "📂"] {
        let marked = format!("{letter}\u{202e}");
        for length in [511, 512, 513, 600] {
            let title = format!("⠂ {}", marked.repeat(length));
            assert_eq!(title_words(&title), Some(letter.repeat(length.min(512))));
        }
    }
}
