use crate::synthesis::{
    rendered::PhonemeTrack, score::PreparedPhrase, stages::duration::DurationResult,
};
use std::cell::Cell;

#[derive(Default)]
enum Preview {
    #[default]
    Inactive,
    Waiting,
    Ready(PhonemeTrack),
}

thread_local! {
    static PREVIEW: Cell<Preview> = const { Cell::new(Preview::Inactive) };
}

pub(crate) fn listen<R>(run: impl FnOnce() -> R) -> R {
    struct Restore(Preview);
    impl Drop for Restore {
        fn drop(&mut self) {
            PREVIEW.set(std::mem::take(&mut self.0));
        }
    }
    let _scope = Restore(PREVIEW.replace(Preview::Waiting));
    run()
}

pub(crate) fn capture(phrase: &PreparedPhrase, duration: &DurationResult) {
    PREVIEW.set(match PREVIEW.take() {
        Preview::Waiting => Preview::Ready(PhonemeTrack::new(phrase, duration)),
        previous => previous,
    });
}

pub(crate) fn take() -> Option<PhonemeTrack> {
    match PREVIEW.take() {
        Preview::Ready(phones) => Some(phones),
        previous => {
            PREVIEW.set(previous);
            None
        }
    }
}
