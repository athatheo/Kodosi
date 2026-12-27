//! How Dosi sounds. The agent can start a spoken reply with a cue for the voice, which nobody reads.

use crate::{
    dosi::conversation::{MAX_TEXT_BYTES, append_clipped},
    speech::Emotion,
};

const SUGGESTIONS: [(Emotion, &str); 6] = [
    (Emotion::Warm, "a greeting or encouragement"),
    (Emotion::Excited, "genuinely good news"),
    (Emotion::Reassuringly, "someone who's worried"),
    (Emotion::Serious, "an important warning"),
    (Emotion::Curious, "genuine curiosity"),
    (Emotion::Chuckles, "an occasional joke"),
];

pub(in crate::dosi) fn suggestions() -> String {
    let choices = SUGGESTIONS
        .iter()
        .map(|(emotion, when)| format!("{} for {when}", emotion.tag()))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "(For this spoken reply only, stay neutral by default. Most replies need no voice cue. \
         If it feels natural, you may start the reply with one cue followed by a space: {choices}. \
         Use only these exact English spellings, even in other languages. Do not use a second cue \
         or put one anywhere else.)"
    )
}

/// Takes the cues out of words that come in pieces.
#[derive(Default)]
pub(in crate::dosi) struct Cues {
    /// The start of what may become a cue.
    pending: String,
    ticks: usize,
    code: usize,
}

impl Cues {
    /// Says whether the text is full. More can follow as long as it is `live`.
    pub(in crate::dosi) fn append(
        &mut self,
        text: &mut String,
        emotion: &mut Option<Emotion>,
        more: &str,
        live: bool,
    ) -> bool {
        let more = std::mem::take(&mut self.pending) + more;
        let mut rest = more.as_str();
        'next: while let Some(sign) = rest.chars().next() {
            if sign == '`' {
                self.ticks += 1;
            } else if self.ticks > 0 {
                let ticks = std::mem::take(&mut self.ticks);
                if self.code == 0 {
                    self.code = ticks;
                } else if self.code == ticks {
                    self.code = 0;
                }
            }
            if sign == '['
                && self.code == 0
                && (text.is_empty()
                    || text.ends_with(char::is_whitespace)
                    || text.ends_with(['.', '!', '?', ':', ';', '。', '！', '？', '，', '؟', '।']))
            {
                for (cue, _) in SUGGESTIONS {
                    let tag = cue.tag();
                    // Even a complete tag may become a Markdown link in the next delta.
                    if live
                        && tag
                            .get(..rest.len())
                            .is_some_and(|s| s.eq_ignore_ascii_case(rest))
                    {
                        self.pending.push_str(rest);
                        break 'next;
                    }
                    if !rest
                        .get(..tag.len())
                        .is_some_and(|s| s.eq_ignore_ascii_case(tag))
                    {
                        continue;
                    }
                    let tail = &rest[tag.len()..];
                    if tail.starts_with(['(', '[']) {
                        break;
                    }
                    if text.trim().is_empty() {
                        emotion.get_or_insert(cue);
                        text.clear();
                    }
                    rest = if text.is_empty() || text.ends_with(char::is_whitespace) {
                        tail.trim_start()
                    } else {
                        tail
                    };
                    continue 'next;
                }
            }
            let (part, tail) = rest.split_at(sign.len_utf8());
            if append_clipped(text, part, MAX_TEXT_BYTES) {
                return true;
            }
            rest = tail;
        }
        false
    }
}
