//! A minimal Typst world: one embedded template, embedded fonts, data passed
//! as `sys.inputs`, and no access to files, packages or the clock.

use std::sync::LazyLock;

use typst::diag::{FileError, FileResult};
use typst::foundations::{Bytes, Datetime, Dict, Duration, Str, Value};
use typst::syntax::{FileId, RootedPath, Source, VirtualPath, VirtualRoot};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::{Library, LibraryExt, World};

/// The invoice template. Edit `invoice.typ` to change the layout.
const TEMPLATE: &str = include_str!("invoice.typ");

/// Inter 4.1 (SIL Open Font License 1.1, see `assets/fonts/OFL.txt`):
/// a sans-serif with tabular figures and full Czech coverage.
const FONT_FILES: [&[u8]; 2] = [
    include_bytes!("../../../assets/fonts/Inter-Regular.ttf"),
    include_bytes!("../../../assets/fonts/Inter-Bold.ttf"),
];

/// Fonts are parsed once per process.
static FONTS: LazyLock<(LazyHash<FontBook>, Vec<Font>)> = LazyLock::new(|| {
    let fonts: Vec<Font> = FONT_FILES
        .iter()
        .flat_map(|data| Font::iter(Bytes::new(*data)))
        .collect();
    (LazyHash::new(FontBook::from_fonts(&fonts)), fonts)
});

#[derive(Debug)]
pub(super) struct InvoiceWorld {
    library: LazyHash<Library>,
    main: FileId,
    source: Source,
}

impl InvoiceWorld {
    /// `data` is the JSON of an [`super::InvoiceView`]; `qr_svg` the QR code.
    pub(super) fn new(data: String, qr_svg: Option<String>) -> InvoiceWorld {
        let mut inputs: Vec<(Str, Value)> = vec![("data".into(), Value::Str(data.into()))];
        if let Some(svg) = qr_svg {
            inputs.push(("qr".into(), Value::Str(svg.into())));
        }
        let library = Library::builder()
            .with_inputs(inputs.into_iter().collect::<Dict>())
            .build();
        let main = FileId::new(RootedPath::new(VirtualRoot::Project, main_path()));
        InvoiceWorld {
            library: LazyHash::new(library),
            main,
            source: Source::new(main, TEMPLATE.to_owned()),
        }
    }
}

fn main_path() -> VirtualPath {
    // A constant, valid path; `new` only fails for paths that escape the root.
    VirtualPath::new("/invoice.typ").unwrap_or_else(|_| unreachable!("constant path is valid"))
}

impl World for InvoiceWorld {
    fn library(&self) -> &LazyHash<Library> {
        &self.library
    }

    fn book(&self) -> &LazyHash<FontBook> {
        &FONTS.0
    }

    fn main(&self) -> FileId {
        self.main
    }

    fn source(&self, id: FileId) -> FileResult<Source> {
        if id == self.main {
            Ok(self.source.clone())
        } else {
            Err(FileError::AccessDenied)
        }
    }

    fn file(&self, id: FileId) -> FileResult<Bytes> {
        if id == self.main {
            Ok(Bytes::from_string(self.source.clone()))
        } else {
            Err(FileError::AccessDenied)
        }
    }

    fn font(&self, index: usize) -> Option<Font> {
        FONTS.1.get(index).cloned()
    }

    /// The template must not depend on the current date; dates come in the
    /// data. Returning `None` makes `datetime.today()` an error.
    fn today(&self, _offset: Option<Duration>) -> Option<Datetime> {
        None
    }
}
