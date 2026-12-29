//! The window: batches on the left, prints in the middle, and one dock at the bottom that always
//! says what the scanner is doing and what has been saved.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Selectable as _, Sizable as _, TitleBar, WindowExt as _,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Div, Entity, FocusHandle, Focusable, KeyDownEvent, ObjectFit,
    PathPromptOptions, Pixels, ScrollStrategy, SharedString, Subscription, Task, UniformListScrollHandle, Window, div,
    img, px, rgb, uniform_list,
};

use ff680w::Stop;
use shoebox_core::archive::{Archive, Batch, Print, Saved};
use shoebox_core::finish;
use shoebox_core::session::{self, Event, Outcome};
use shoebox_core::upright::Upright;
use shoebox_core::when::When;

use crate::config::{self, Config};
use crate::pictures::{Look, Pictures};
use crate::theme::PENCIL;

mod batches;
mod changes;
mod details;
mod dock;
mod keys;
mod large;
mod library;
mod outside;
mod prints;
mod scanning;
mod side;
mod window;

use details::Form;
use outside::{Job, SecondCopy};

const SIDEBAR: Pixels = px(248.);
/// Wide enough for buttons to have words on them.
const WIDE: Pixels = px(1100.);
const PAD: f32 = 20.;
const SMALLEST_CELL: f32 = 232.;
const CAPTION: f32 = 44.;
const THUMB: u32 = 560;
const LARGE: u32 = 1600;
const HOW_TO_LOAD: &str = "Load up to 36 prints, face up, top edge first";

type PickFolder = Rc<dyn Fn(&'static str, &mut App) -> Task<Result<Option<PathBuf>, String>>>;
pub type Eject = Box<dyn FnOnce() -> Result<(), String> + Send>;
type Start = Rc<dyn Fn(Archive, Arc<Batch>, Option<Arc<Upright>>, Stop, async_channel::Sender<Event>)>;

/// Where the app gets its prints and its scanner. Tests bring their own.
pub struct Setup {
    pub open: Rc<dyn Fn() -> Result<Archive, Problem>>,
    pub start: Start,
    pub pick_folder: PickFolder,
    /// Keep prints in this folder from now on.
    pub use_folder: fn(&Path) -> Result<(), String>,
    /// Lets go of the drive the prints are on, when it is one that can be unplugged.
    pub eject: fn() -> Option<Eject>,
    pub model: PathBuf,
    /// Where a second copy goes, and how to remember it.
    pub second_copy: Option<String>,
    pub remember_second_copy: fn(Option<&str>) -> Result<(), String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Problem {
    /// No folder has been chosen yet.
    NoFolder,
    Drive(String),
}

impl Setup {
    pub fn from_config() -> Self {
        Self {
            open: Rc::new(|| Config::load().ok_or(Problem::NoFolder)?.open().map_err(Problem::Drive)),
            start: Rc::new(|archive, batch, upright, stop, events| {
                session::scan(ff680w::Scanner::open, archive, batch, upright, stop, events);
            }),
            pick_folder: Rc::new(ask_for_folder),
            use_folder: |folder| Config::choose(folder).map(drop).map_err(|error| error.to_string()),
            eject: || {
                let config = Config::load().filter(|config| config.drive.is_some())?;
                Some(Box::new(move || config.eject()))
            },
            model: config::model(),
            second_copy: Config::load().and_then(|config| config.second_copy),
            remember_second_copy: Config::keep_second_copy,
        }
    }
}

fn ask_for_folder(prompt: &'static str, cx: &mut App) -> Task<Result<Option<PathBuf>, String>> {
    let options = PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some(prompt.into()) };
    let picked = cx.prompt_for_paths(options);
    cx.spawn(async move |_| match picked.await {
        Ok(Ok(paths)) => Ok(paths.and_then(|paths| paths.into_iter().next())),
        Ok(Err(error)) => Err(format!("The folder picker wouldn't open. {error}")),
        Err(_) => Ok(None),
    })
}

#[derive(Clone, PartialEq)]
enum Place {
    Batch(PathBuf),
    /// Everything that matches what was typed in Find.
    Found,
    Removed,
}

#[derive(Clone, Copy, PartialEq)]
enum Shown {
    All,
    ToCheck,
}

#[derive(Clone, Copy, PartialEq)]
enum Sides {
    Both,
    Front,
    Back,
}

#[derive(Clone)]
struct Item {
    batch: Arc<Batch>,
    print: Print,
}

#[derive(Default)]
struct Progress {
    /// The batch it is feeding into.
    folder: PathBuf,
    fed: usize,
    saved: usize,
    stop: Stop,
}

enum Naming {
    New,
    Rename(PathBuf),
    /// A new batch for the chosen prints.
    NewForChosen,
}

/// What the dock says when nothing is being scanned.
#[derive(Default)]
struct Message {
    text: SharedString,
    trouble: bool,
    undo: bool,
    show_marked: bool,
}

enum Undo {
    Remove(Vec<(Arc<Batch>, Vec<String>)>),
    /// The prints as they were.
    Edit(Vec<Item>),
    Move {
        away: Arc<Batch>,
        homes: Vec<(Arc<Batch>, Vec<String>)>,
    },
}

pub struct Shoebox {
    setup: Setup,
    archive: Option<Archive>,
    /// Keeps other windows out of the archive for as long as it is open here.
    hold: Option<fs::File>,
    problem: Option<Problem>,
    ejected: bool,
    can_eject: bool,
    batches: Vec<Arc<Batch>>,
    place: Option<Place>,
    items: Vec<Item>,
    shown: Shown,
    selected: BTreeSet<String>,
    /// Where a run of prints chosen with Shift starts, and where the arrow keys move from.
    anchor: Option<String>,
    open: Option<String>,
    sides: Sides,
    fresh: HashSet<String>,
    progress: Option<Progress>,
    message: Option<Message>,
    undo: Vec<Undo>,
    naming: Option<Naming>,
    name: Entity<InputState>,
    find: Entity<InputState>,
    /// Where to go back to when Find is cleared.
    before_find: Option<Place>,
    form: Form,
    /// How copies should come out, kept from one time to the next.
    look: finish::Look,
    job: Option<Job>,
    second_copy: SecondCopy,
    copy_round: usize,
    copying: Option<Stop>,
    ejecting: bool,
    /// Close the window as soon as nothing is left half done.
    closing: bool,
    pictures: Pictures,
    upright: Option<Arc<Upright>>,
    straightening: bool,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    columns: usize,
    _subscriptions: Vec<Subscription>,
}

impl Focusable for Shoebox {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// Every word has to turn up somewhere in what is known about the print.
fn matches(print: &Print, batch: &str, words: &[&str]) -> bool {
    let when = When::read(&print.when).map(|when| when.describe()).unwrap_or_default();
    let people = print.people.join(" ");
    let known = [&print.id, &print.note, &print.when, &when, &print.place, &people, batch].join(" ").to_lowercase();
    words.iter().all(|word| known.contains(word))
}

fn icon(name: &str) -> Icon {
    Icon::default().path(format!("icons/{name}.svg"))
}

fn count(number: usize, thing: &str) -> String {
    format!("{number} {thing}{}", if number == 1 { "" } else { "s" })
}

fn gigabytes(bytes: u64) -> String {
    match bytes as f64 / 1e9 {
        size if size < 0.1 => format!("{:.0} MB", size * 1000.),
        size if size < 10. => format!("{size:.1} GB"),
        size => format!("{size:.0} GB"),
    }
}

impl Shoebox {
    pub fn new(setup: Setup, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Blue album 1985"));
        let find = cx.new(|cx| InputState::new(window, cx).placeholder("Find a name, place or year"));
        let form = Form::new(window, cx);
        let mut subscriptions = vec![
            cx.subscribe_in(&find, window, |this, _, event, window, cx| match event {
                InputEvent::Change => this.look_for(cx),
                InputEvent::PressEnter { .. } => window.focus(&this.focus, cx),
                _ => {}
            }),
            cx.subscribe_in(&name, window, |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.finish_naming(window, cx),
                InputEvent::Blur => {
                    this.naming = None;
                    cx.notify();
                }
                _ => {}
            }),
        ];
        subscriptions.extend(form.listen(window, cx));
        let model = setup.model.clone();
        let loading = cx.background_executor().spawn(async move { Upright::load(&model).map(Arc::new) });
        cx.spawn(async move |this, cx| {
            let upright = loading.await;
            let _ = this.update(cx, |this, cx| {
                this.upright = upright;
                this.straighten(cx);
            });
        })
        .detach();
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let this = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            this.update(cx, |this, cx| this.may_close(window, cx)).unwrap_or(true)
        });
        let mut this = Self {
            setup,
            archive: None,
            hold: None,
            problem: None,
            ejected: false,
            can_eject: false,
            batches: Vec::new(),
            place: None,
            items: Vec::new(),
            shown: Shown::All,
            selected: BTreeSet::new(),
            anchor: None,
            open: None,
            sides: Sides::Both,
            fresh: HashSet::new(),
            progress: None,
            message: None,
            undo: Vec::new(),
            naming: None,
            name,
            find,
            before_find: None,
            form,
            look: finish::Look::default(),
            job: None,
            second_copy: SecondCopy::None,
            copy_round: 0,
            copying: None,
            ejecting: false,
            closing: false,
            pictures: Pictures::default(),
            upright: None,
            straightening: false,
            focus,
            scroll: UniformListScrollHandle::new(),
            columns: 1,
            _subscriptions: subscriptions,
        };
        this.reload(cx);
        this.copy_soon(cx);
        this
    }

    /// Where a print is among the ones on show.
    fn place_of(&self, id: &str) -> Option<usize> {
        self.items.iter().position(|item| item.print.id == id)
    }

    fn say(&mut self, text: impl Into<SharedString>, undo: bool, cx: &mut Context<Self>) {
        self.message = Some(Message { text: text.into(), undo, ..Message::default() });
        cx.notify();
    }

    fn complain(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.message = Some(Message { text: text.into(), trouble: true, ..Message::default() });
        cx.notify();
    }

    /// The prints an action applies to: the open one, or the selection.
    fn chosen(&self) -> Vec<Item> {
        self.items
            .iter()
            .filter(|item| {
                self.open.as_ref().map_or(self.selected.contains(&item.print.id), |open| *open == item.print.id)
            })
            .cloned()
            .collect()
    }

    fn by_batch(items: &[Item]) -> Vec<(Arc<Batch>, Vec<String>)> {
        let mut groups: Vec<(Arc<Batch>, Vec<String>)> = Vec::new();
        for item in items {
            match groups.iter_mut().find(|(batch, _)| Arc::ptr_eq(batch, &item.batch)) {
                Some((_, ids)) => ids.push(item.print.id.clone()),
                None => groups.push((item.batch.clone(), vec![item.print.id.clone()])),
            }
        }
        groups
    }
}
