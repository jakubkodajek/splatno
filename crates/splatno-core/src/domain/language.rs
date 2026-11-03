//! Invoice language. Independent from the UI language.

text_enum! {
    /// Language an invoice is printed in.
    pub enum Language {
        Czech => "cs",
        English => "en",
    }
}

// Written by hand because `text_enum!` owns the derive list.
#[allow(clippy::derivable_impls)]
impl Default for Language {
    fn default() -> Self {
        Language::Czech
    }
}
