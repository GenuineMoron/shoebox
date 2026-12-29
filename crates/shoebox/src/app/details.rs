//! What people know about their prints: when, where, who, and the story.
//!
//! The same form serves one print or a hundred. What is typed applies to all the chosen prints, and
//! it saves itself as you leave a field.

use super::*;

const SUGGESTIONS: usize = 6;

#[derive(Clone, Copy, PartialEq)]
enum Field {
    When,
    Where,
    Who,
    Note,
}

const FIELDS: [Field; 4] = [Field::When, Field::Where, Field::Who, Field::Note];

impl Field {
    fn label(self) -> &'static str {
        match self {
            Self::When => "When",
            Self::Where => "Where",
            Self::Who => "Who",
            Self::Note => "Note",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Self::When => "about 1985",
            Self::Where => "Whitstable beach",
            Self::Who => "Mum, Uncle Pete",
            Self::Note => "The story, or what the back says",
        }
    }

    fn read(self, print: &Print) -> String {
        match self {
            Self::When => print.when.clone(),
            Self::Where => print.place.clone(),
            Self::Who => print.people.join(", "),
            Self::Note => print.note.clone(),
        }
    }

    fn write(self, print: &mut Print, text: &str) {
        match self {
            Self::When => print.when = text.into(),
            Self::Where => print.place = text.into(),
            Self::Who => print.people = names(text),
            Self::Note => print.note = text.into(),
        }
    }
}

fn names(text: &str) -> Vec<String> {
    let mut names = Vec::new();
    for name in text.split(',').map(str::trim).filter(|name| !name.is_empty()) {
        if !names.iter().any(|other| other == name) {
            names.push(name.to_owned());
        }
    }
    names
}

struct Slot {
    input: Entity<InputState>,
    /// What the prints said when the form opened on them.
    loaded: String,
    /// The prints say different things, so an empty field means "leave them be".
    differ: bool,
}

pub(super) struct Form {
    slots: [Slot; 4],
    /// The prints the form is showing. What is typed goes to them, even once they are out of sight.
    prints: Vec<Item>,
    /// Open under the grid. It is always there when a print is open.
    pub shown: bool,
    /// Names and places already used, the most common first.
    people: Vec<String>,
    places: Vec<String>,
}

impl Form {
    pub fn new(window: &mut Window, cx: &mut Context<Shoebox>) -> Self {
        let slots = FIELDS.map(|field| Slot {
            input: cx.new(|cx| InputState::new(window, cx).placeholder(field.hint())),
            loaded: String::new(),
            differ: false,
        });
        Self { slots, prints: Vec::new(), shown: false, people: Vec::new(), places: Vec::new() }
    }

    pub fn listen(&self, window: &mut Window, cx: &mut Context<Shoebox>) -> Vec<Subscription> {
        self.slots
            .iter()
            .map(|slot| {
                cx.subscribe_in(&slot.input, window, |this, _, event, window, cx| match event {
                    InputEvent::PressEnter { .. } if this.open.is_some() => this.step(1, window, cx),
                    InputEvent::PressEnter { .. } | InputEvent::Blur => this.keep_details(cx),
                    InputEvent::Change => cx.notify(),
                    InputEvent::Focus => {}
                })
            })
            .collect()
    }

    pub fn focused(&self, window: &Window, cx: &App) -> Option<usize> {
        self.slots.iter().position(|slot| slot.input.focus_handle(cx).is_focused(window))
    }

    pub fn focus(&self, place: usize, window: &mut Window, cx: &mut App) {
        self.slots[place].input.update(cx, |input, cx| input.focus(window, cx));
    }

    /// Read the prints again the next time the form is drawn.
    pub fn forget(&mut self) {
        self.prints.clear();
        for slot in &mut self.slots {
            slot.loaded.clear();
        }
    }

    /// Learn the names and places in use, to offer them again.
    pub fn learn(&mut self, batches: &[Arc<Batch>]) {
        let (mut people, mut places) = (HashMap::new(), HashMap::new());
        for batch in batches {
            for print in &batch.log().prints {
                for name in &print.people {
                    *people.entry(name.clone()).or_insert(0) += 1;
                }
                if !print.place.is_empty() {
                    *places.entry(print.place.clone()).or_insert(0) += 1;
                }
            }
        }
        (self.people, self.places) = (by_use(people), by_use(places));
    }
}

fn by_use(counts: HashMap<String, usize>) -> Vec<String> {
    let mut counts: Vec<_> = counts.into_iter().collect();
    counts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    counts.into_iter().map(|(text, _)| text).collect()
}

impl Shoebox {
    /// Show the chosen prints in the form, once what was typed for the last ones is kept.
    pub(super) fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = self.chosen();
        let id = |item: &Item| item.print.id.clone();
        if chosen.iter().map(id).eq(self.form.prints.iter().map(id)) {
            return;
        }
        self.keep_details(cx);
        for (field, slot) in FIELDS.into_iter().zip(&mut self.form.slots) {
            let mut said = chosen.iter().map(|item| field.read(&item.print));
            let first = said.next().unwrap_or_default();
            slot.differ = said.any(|other| other != first);
            // A field is one line, so a caption with line breaks is shown with spaces.
            slot.loaded =
                if slot.differ { String::new() } else { first.split_whitespace().collect::<Vec<_>>().join(" ") };
            let (text, hint) =
                (slot.loaded.clone(), if slot.differ { "They differ. Type to change them all" } else { field.hint() });
            slot.input.update(cx, |input, cx| {
                input.set_placeholder(hint, window, cx);
                input.set_value(text, window, cx);
            });
        }
        self.form.prints = chosen;
        cx.notify();
    }

    /// Save what was typed, for every print the form is showing.
    pub(super) fn keep_details(&mut self, cx: &mut Context<Self>) {
        let mut changes = Vec::new();
        for (field, slot) in FIELDS.into_iter().zip(&mut self.form.slots) {
            let text = slot.input.read(cx).value().trim().to_owned();
            if text != slot.loaded {
                slot.loaded.clone_from(&text);
                slot.differ = false;
                changes.push((field, text));
            }
        }
        if changes.is_empty() {
            return;
        }
        // As they are now, so that undoing this undoes nothing else.
        let now = |item: &Item| {
            let print = item.batch.log().prints.iter().find(|print| print.id == item.print.id)?.clone();
            Some(Item { batch: item.batch.clone(), print })
        };
        let about: Vec<Item> = self.form.prints.iter().filter_map(now).collect();
        let many = about.len() > 1;
        let total = about.len();
        self.edit(about, cx, |print| {
            for (field, text) in &changes {
                field.write(print, text);
            }
        });
        if many {
            self.say(format!("Changed {}.", count(total, "print")), true, cx);
        }
    }

    /// Add a name or place to every print in the form.
    fn add(&mut self, field: Field, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let place = FIELDS.iter().position(|other| *other == field).unwrap_or(0);
        let now = self.form.slots[place].input.read(cx).value().trim().trim_end_matches(',').to_owned();
        let text = match field {
            Field::Who if !now.is_empty() => format!("{now}, {text}"),
            _ => text.to_owned(),
        };
        self.form.slots[place].input.update(cx, |input, cx| input.set_value(text, window, cx));
        self.keep_details(cx);
    }

    pub(super) fn details(&mut self, cx: &mut Context<Self>) -> Div {
        let muted = cx.theme().muted_foreground;
        let typed = FIELDS.map(|field| {
            let slot = &self.form.slots[FIELDS.iter().position(|other| *other == field).unwrap_or(0)];
            slot.input.read(cx).value().trim().to_owned()
        });
        let understood = match When::read(&typed[0]) {
            Some(when) if when.describe() != typed[0] => when.describe(),
            Some(_) => String::new(),
            None if typed[0].is_empty() => String::new(),
            None => "kept as written".into(),
        };
        let field = |place: usize, extra: String| {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .min_w_0()
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .gap_2()
                        .text_xs()
                        .text_color(muted)
                        .child(FIELDS[place].label())
                        .child(div().truncate().child(extra)),
                )
                .child(Input::new(&self.form.slots[place].input).small())
        };
        let form = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .gap_3()
                    .child(field(0, understood).w(px(190.)).flex_none())
                    .child(field(1, String::new()).flex_1())
                    .child(field(2, String::new()).flex_1()),
            )
            .child(field(3, String::new()));
        let used = names(&typed[2]);
        let people = self.form.people.iter().filter(|name| !used.contains(name)).map(|name| (Field::Who, name.clone()));
        let places =
            self.form.places.iter().filter(|place| **place != typed[1]).map(|place| (Field::Where, place.clone()));
        let offers: Vec<_> = places.take(SUGGESTIONS / 2).chain(people.take(SUGGESTIONS)).collect();
        form.when(!offers.is_empty(), |form| {
            form.child(div().flex().gap_1().overflow_hidden().children(offers.into_iter().map(|(field, text)| {
                let picture = if field == Field::Who { "user" } else { "map-pin" };
                Button::new(SharedString::from(format!("{picture}-{text}")))
                    .outline()
                    .xsmall()
                    .icon(icon(picture))
                    .label(text.clone())
                    .on_click(cx.listener(move |this, _, window, cx| this.add(field, &text, window, cx)))
            })))
        })
    }
}
