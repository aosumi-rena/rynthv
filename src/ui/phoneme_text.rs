use std::{borrow::Cow, ops::Range};

pub(super) fn label(token: &str) -> &str {
    token
        .strip_prefix("xsampa:")
        .filter(|s| !s.is_empty())
        .unwrap_or(token)
}

pub(super) fn display(text: &str) -> Cow<'_, str> {
    if text.contains("xsampa:") {
        let mut out = String::with_capacity(text.len());
        let mut start = 0;
        for (range, word) in tokens(text) {
            out.push_str(&text[start..range.start]);
            out.push_str(label(word));
            start = range.end;
        }
        out.push_str(&text[start..]);
        Cow::Owned(out)
    } else {
        Cow::Borrowed(text)
    }
}

fn tokens(text: &str) -> impl Iterator<Item = (Range<usize>, &str)> {
    text.split_whitespace().map(move |word| {
        let start = word.as_ptr() as usize - text.as_ptr() as usize;
        (start..start + word.len(), word)
    })
}

pub(super) fn update(
    raw: &mut String,
    edited: &str,
    caret: usize,
    picked: Option<(usize, String)>,
) {
    if picked.is_none() && !raw.contains("xsampa:") {
        raw.clear();
        raw.push_str(edited);
        return;
    }
    let old = display(raw);
    if *old == *edited && picked.is_none() {
        return;
    }
    let caret = picked.as_ref().map_or_else(
        || {
            edited
                .char_indices()
                .nth(caret)
                .map_or(edited.len(), |(i, _)| i)
        },
        |(start, word)| start + label(word).len(),
    );
    let suffix = old
        .chars()
        .rev()
        .zip(edited[caret..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum::<usize>();
    let prefix = old[..old.len() - suffix]
        .chars()
        .zip(edited[..edited.len() - suffix].chars())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum::<usize>();
    let source: Vec<_> = tokens(&old).zip(raw.split_whitespace()).collect();
    let mut out = String::with_capacity(edited.len());
    let mut previous = 0;
    for (range, new) in tokens(edited) {
        out.push_str(&edited[previous..range.start]);
        let prior = if range.end <= prefix {
            Some(range.clone())
        } else if range.start >= edited.len() - suffix {
            Some(
                (old.len() - (edited.len() - range.start))
                    ..(old.len() - (edited.len() - range.end)),
            )
        } else {
            None
        };
        let replacement = picked
            .as_ref()
            .filter(|(start, _)| *start == range.start)
            .map(|(_, s)| s.as_str())
            .or_else(|| {
                prior.and_then(|p| {
                    source
                        .iter()
                        .find(|((r, shown), _)| *r == p && *shown == new)
                        .map(|(_, wire)| *wire)
                })
            });
        out.push_str(replacement.unwrap_or(new));
        previous = range.end;
    }
    out.push_str(&edited[previous..]);
    *raw = out;
}

pub(super) fn field(
    ui: &mut eframe::egui::Ui,
    raw: &mut String,
    add: impl FnOnce(&mut eframe::egui::Ui, &mut String) -> eframe::egui::Response,
) {
    let mut visible = display(raw).into_owned();
    let response = add(ui, &mut visible);
    if response.changed() {
        let caret = eframe::egui::TextEdit::load_state(ui.ctx(), response.id)
            .and_then(|s| s.cursor.char_range())
            .map_or(usize::MAX, |r| r.primary.index.into());
        update(raw, &visible, caret, None);
    }
}
