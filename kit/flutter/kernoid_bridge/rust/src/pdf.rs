// SPDX-License-Identifier: MIT
//! PDFs as pictures, drawn by the changed hayro in `../hayro`. A file comes from anywhere, so opening it and drawing a
//! page each run on a thread of their own, within a budget of time and memory; a panic there is an error here.

use std::fmt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use hayro::hayro_interpret::font::FontQuery;
use hayro::hayro_interpret::{InterpreterSettings, InterpreterWarning};
use hayro::hayro_syntax::budget::{self, Budget, Stop};
use hayro::hayro_syntax::{LoadPdfError, Pdf};
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings};

mod appearance;
mod fonts;
#[cfg(test)]
mod tests;

/// What a phone gives an app before it ends it is far less than what a computer has.
const MEMORY: usize = if cfg!(any(target_os = "ios", target_os = "android")) { 512 << 20 } else { 1 << 30 };
const TIME: Duration = Duration::from_secs(20);
/// How long after its time a thread may take to notice.
const GRACE: Duration = Duration::from_secs(5);
/// A file that keeps more than this of what it decoded is opened anew.
const KEPT: usize = 64 << 20;
/// hayro's functions call themselves for what is nested; the threads of an app have 512 KiB to 2 MiB.
const STACK: usize = 16 << 20;
/// The most pixels of a page's picture, and of one of its sides.
const PIXELS: f64 = 40e6;
const SIDE: f64 = 16_384.0;

/// Why there is no picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The file cannot be read, is not a PDF, or has no pages.
    Unreadable,
    /// The file is encrypted, and not with an empty password.
    Password,
    /// It would take too much memory.
    TooLarge,
    /// It takes too long.
    TooSlow,
    /// The file was closed.
    Closed,
    /// hayro failed.
    Failed,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unreadable => "not a PDF that can be read",
            Self::Password => "the PDF needs a password",
            Self::TooLarge => "the PDF needs too much memory",
            Self::TooSlow => "the PDF takes too long",
            Self::Closed => "the PDF was closed",
            Self::Failed => "the PDF cannot be drawn",
        })
    }
}

impl std::error::Error for Error {}

/// A page as a picture.
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// Red, green, blue and alpha, a byte each, line by line from the top.
    pub pixels: Vec<u8>,
    /// What is missing in it.
    pub missing: Missing,
}

impl fmt::Debug for Picture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { width, height, missing, .. } = self;
        f.debug_struct("Picture")
            .field("width", width)
            .field("height", height)
            .field("missing", missing)
            .finish_non_exhaustive()
    }
}

/// What a picture lacks although it could be drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Missing {
    /// Text whose font the file does not bring and the system does not have.
    pub fonts: bool,
    /// Pictures that cannot be read.
    pub images: bool,
}

/// A file that is open.
pub struct Document {
    bytes: Arc<Vec<u8>>,
    /// The file as hayro has read it, and how many bytes that keeps.
    opened: Mutex<(Arc<Pdf>, usize)>,
    /// Each page's width and height.
    sizes: Vec<(f32, f32)>,
    closed: Arc<AtomicBool>,
}

impl fmt::Debug for Document {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Document").field("pages", &self.sizes.len()).finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One at a time, whatever the file: the memory is for all.
static TURN: Mutex<()> = Mutex::new(());

/// Runs `f` on a thread of its own within a budget; with what it returns comes how many bytes the file keeps.
fn guarded<T: Send + 'static>(
    closed: &Arc<AtomicBool>,
    f: impl FnOnce() -> Result<T, Error> + Send + 'static,
) -> Result<(T, usize), Error> {
    let _turn = lock(&TURN);
    if closed.load(Ordering::Relaxed) {
        return Err(Error::Closed);
    }

    let own = Budget { until: Some(Instant::now() + TIME), cancelled: closed.clone(), memory: MEMORY };
    let (sender, receiver) = sync_channel(1);
    let thread = thread::Builder::new().name("pdf".to_owned()).stack_size(STACK).spawn(move || {
        // Nobody listens any more: too late.
        let _ = sender.send(budget::run(own, f));
    });
    thread.map_err(|_| Error::Failed)?;

    let (result, report) = receiver.recv_timeout(TIME + GRACE).map_err(|why| match why {
        RecvTimeoutError::Timeout => Error::TooSlow,
        // The thread panicked.
        RecvTimeoutError::Disconnected => Error::Failed,
    })?;
    // What was stopped is incomplete, whatever came of it.
    match report.stopped {
        Some(Stop::Memory) => Err(Error::TooLarge),
        Some(Stop::Time) => Err(Error::TooSlow),
        Some(Stop::Cancelled) => Err(Error::Closed),
        None => Ok((result?, report.kept)),
    }
}

fn read(bytes: &Arc<Vec<u8>>) -> Result<Pdf, Error> {
    Pdf::new(bytes.clone()).map_err(|error| match error {
        LoadPdfError::Decryption(_) => Error::Password,
        LoadPdfError::Invalid => Error::Unreadable,
    })
}

impl Document {
    /// Opens a file.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, Error> {
        Self::new(std::fs::read(path).map_err(|_| Error::Unreadable)?)
    }

    /// Reads a file that is in memory.
    pub fn new(bytes: Vec<u8>) -> Result<Self, Error> {
        let bytes = Arc::new(bytes);
        let closed = Arc::default();
        let own = bytes.clone();
        let ((pdf, sizes), kept) = guarded(&closed, move || {
            let pdf = read(&own)?;
            let size = |(width, height): (f32, f32)| (width.clamp(1.0, 1e6), height.clamp(1.0, 1e6));
            let sizes = pdf.pages().iter().map(|page| size(page.render_dimensions())).collect::<Vec<_>>();
            if sizes.is_empty() { Err(Error::Unreadable) } else { Ok((pdf, sizes)) }
        })?;
        Ok(Self { bytes, opened: Mutex::new((Arc::new(pdf), kept)), sizes, closed })
    }

    /// The width and height of each page, in points.
    pub fn sizes(&self) -> &[(f32, f32)] {
        &self.sizes
    }

    /// Draws a page on white, so many pixels wide – or fewer, if it is very long.
    pub fn draw(&self, page: usize, width: u32) -> Result<Picture, Error> {
        let (across, down) = self.sizes.get(page).copied().ok_or(Error::Unreadable)?;
        let (across, down) = (f64::from(across), f64::from(down));
        let scale = (f64::from(width.max(1)) / across)
            .min(SIDE / across)
            .min(SIDE / down)
            .min((PIXELS / (across * down)).sqrt());
        let side = |length: f64| (length * scale).round().max(1.0) as u16;
        let (width, height) = (side(across), side(down));

        let (pdf, kept) = lock(&self.opened).clone();
        let anew = (kept > KEPT).then(|| self.bytes.clone());
        let ((picture, pdf), kept_now) = guarded(&self.closed, move || {
            let pdf = match anew {
                Some(bytes) => Arc::new(read(&bytes)?),
                None => pdf,
            };
            let picture = picture(&pdf, page, width, height)?;
            Ok((picture, pdf))
        })?;
        let kept = if kept > KEPT { kept_now } else { kept + kept_now };
        *lock(&self.opened) = (pdf, kept);
        Ok(picture)
    }

    /// Stops what is being drawn; nothing is drawn after that.
    pub fn close(&self) {
        self.closed.store(true, Ordering::Relaxed);
    }
}

impl Drop for Document {
    fn drop(&mut self) {
        self.close();
    }
}

fn picture(pdf: &Pdf, page: usize, width: u16, height: u16) -> Result<Picture, Error> {
    let page = pdf.pages().get(page).ok_or(Error::Unreadable)?;
    let count = usize::from(width) * usize::from(height);
    let mut pixels = vec![0; count * 4];
    let missing = Arc::<Noticed>::default();
    let (across, down) = page.render_dimensions();
    let scale =
        PixmapSettings { x_scale: f32::from(width) / across, y_scale: f32::from(height) / down, bg_color: WHITE };
    hayro::render_to(
        page,
        &RenderCache::new(),
        &settings(&missing),
        &RenderSettings::default(),
        &scale,
        (width, height),
        &mut pixels,
    );
    Ok(Picture {
        width: width.into(),
        height: height.into(),
        pixels,
        missing: Missing {
            fonts: missing.fonts.load(Ordering::Relaxed),
            images: missing.images.load(Ordering::Relaxed),
        },
    })
}

#[derive(Default)]
struct Noticed {
    fonts: AtomicBool,
    images: AtomicBool,
}

fn settings(missing: &Arc<Noticed>) -> InterpreterSettings {
    let mut settings = InterpreterSettings::default();
    let noticed = missing.clone();
    settings.warning_sink = Arc::new(move |warning| match warning {
        InterpreterWarning::ImageDecodeFailure => noticed.images.store(true, Ordering::Relaxed),
        InterpreterWarning::UnsupportedFont => noticed.fonts.store(true, Ordering::Relaxed),
        _ => {}
    });
    let noticed = missing.clone();
    let own = settings.font_resolver.clone();
    settings.font_resolver = Arc::new(move |query| {
        if let FontQuery::Fallback(font) = query
            && let Some(collection) = &font.character_collection
        {
            let found = fonts::of_system(&collection.family);
            if found.is_none() || !fonts::is_complete(&collection.family) {
                noticed.fonts.store(true, Ordering::Relaxed);
            }
            return found.or_else(|| own(query));
        }
        own(query)
    });
    let noticed = missing.clone();
    settings.appearance = Some(Arc::new(move |annot, xref| appearance::of_annotation(annot, xref, &noticed.fonts)));
    settings
}
