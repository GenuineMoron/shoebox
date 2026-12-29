//! Prints going out and coming in: copies to share, a second copy to keep safe, and photos brought
//! in from other people. Each runs in the background and reports in the dock or under "saved".

use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use gpui_kit::component::switch::Switch;
use shoebox_core::bring::{self, Found};
use shoebox_core::copies::{self, Place as CopyPlace};

use super::*;

/// For websites: big enough for any screen, small enough to load quickly.
const WEB: u32 = 2048;
/// Let a burst of typing finish before copying it.
const SETTLE: Duration = Duration::from_secs(15);

/// Something running in the background that the dock shows.
pub(super) struct Job {
    pub doing: &'static str,
    pub done: usize,
    pub total: usize,
    pub stop: Stop,
    pub adds_prints: bool,
}

#[derive(Default)]
pub(super) enum SecondCopy {
    #[default]
    None,
    Waiting,
    Copying {
        done: usize,
        total: usize,
    },
    Good,
    Trouble(String),
}

enum Step {
    Done(usize, usize),
    /// On to something that can't say how far it has got.
    Now(&'static str),
    Finished(Result<String, String>),
}

impl Shoebox {
    /// Do something slow on its own thread, and hear about it here.
    fn work(
        &mut self,
        cx: &mut Context<Self>,
        work: impl FnOnce(&(dyn Fn(Step) + Sync)) -> Result<String, String> + Send + 'static,
        heard: impl Fn(&mut Self, Step, &mut Context<Self>) + 'static,
    ) {
        let (steps, incoming) = async_channel::unbounded();
        thread::spawn(move || {
            let result = work(&|step| {
                let _ = steps.send_blocking(step);
            });
            let _ = steps.send_blocking(Step::Finished(result));
        });
        cx.spawn(async move |this, cx| {
            while let Ok(step) = incoming.recv().await {
                if this.update(cx, |this, cx| heard(this, step, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn heard_job(&mut self, step: Step, cx: &mut Context<Self>) {
        match step {
            Step::Done(done, total) => {
                if let Some(job) = &mut self.job {
                    (job.done, job.total) = (done, total);
                }
            }
            Step::Now(doing) => {
                if let Some(job) = &mut self.job {
                    (job.doing, job.done, job.total) = (doing, 0, 0);
                }
            }
            Step::Finished(result) => {
                self.job = None;
                match result {
                    Ok(text) => self.say(text, false, cx),
                    Err(text) => self.complain(text, cx),
                }
                self.close_if_done(cx);
            }
        }
        cx.notify();
    }

    /// Something is using the drive.
    pub(super) fn busy(&self) -> bool {
        self.progress.is_some() || self.job.is_some() || self.ejecting || self.copying.is_some()
    }

    /// Only one thing runs in the dock at a time. Time can pass while someone picks a folder, so
    /// this is asked again once they have.
    fn start(&mut self, job: Job, cx: &mut Context<Self>) -> bool {
        let free = self.job.is_none() && !self.ejecting && !(job.adds_prints && self.progress.is_some());
        if free {
            self.job = Some(job);
        } else {
            self.complain("Something else is still running. Try again when it has finished.", cx);
        }
        free
    }

    /// Read every file back and compare it with its fingerprint, here and in the second copy.
    pub(super) fn check_files(&mut self, cx: &mut Context<Self>) {
        let Some(archive) = self.archive.clone() else { return };
        let place = self.setup.second_copy.as_deref().and_then(CopyPlace::read);
        let files: Vec<_> = self
            .batches
            .iter()
            .flat_map(|batch| {
                batch
                    .log()
                    .prints
                    .iter()
                    .flat_map(Print::files)
                    .cloned()
                    .collect::<Vec<_>>()
                    .into_iter()
                    .map(|file| (batch.clone(), file))
            })
            .collect();
        let (total, stop) = (files.len(), Stop::default());
        let job = Job { doing: "Checking every file", done: 0, total, stop: stop.clone(), adds_prints: false };
        if !self.start(job, cx) {
            return;
        }
        self.work(
            cx,
            move |tell| {
                let (mut done, mut problems) = (0, Vec::new());
                for (batch, file) in &files {
                    if stop.is_wanted() {
                        break;
                    }
                    // One that was moved or removed meanwhile isn't missing.
                    let still_here =
                        || batch.log().prints.iter().flat_map(Print::files).any(|now| now.file == file.file);
                    problems.extend(batch.problem_with(file).filter(|_| still_here()));
                    done += 1;
                    tell(Step::Done(done, total));
                }
                let mut good = format!("{} read back exactly as they were saved.", count(done, "file"));
                if let Some(place) = place.filter(|_| !stop.is_wanted()) {
                    tell(Step::Now("Checking the second copy"));
                    problems.extend(copies::check(&archive, &place).map_err(|error| error.to_string())?);
                    good += " So did the second copy.";
                }
                match problems.first() {
                    None if stop.is_wanted() => Ok(format!("Stopped. The first {good}")),
                    None => Ok(good),
                    Some(first) => Err(format!("{} found. {first}", count(problems.len(), "problem"))),
                }
            },
            Self::heard_job,
        );
    }

    // Copies to share

    pub(super) fn offer_copies(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.keep_details(cx);
        let chosen = self.chosen();
        let prints = if chosen.is_empty() { self.items.clone() } else { chosen };
        let this = cx.entity();
        window.open_dialog(cx, move |dialog, _, cx| {
            let look = this.read(cx).look.clone();
            let change = |edit: fn(&mut finish::Look, bool)| {
                let this = this.clone();
                move |on: &bool, _: &mut Window, cx: &mut App| {
                    this.update(cx, |this, cx| {
                        edit(&mut this.look, *on);
                        cx.notify();
                    });
                }
            };
            let (start, prints) = (this.clone(), prints.clone());
            dialog
                .title(format!("Make copies of {}", count(prints.len(), "print")))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_4()
                        .child(div().text_sm().text_color(cx.theme().muted_foreground).child(
                            "Neat JPEGs to share, print or put on a website: trimmed, the right way up, with dust lines mended and everything you know about them written inside. Your originals stay as they are.",
                        ))
                        .child(
                            Switch::new("colour")
                                .label("Bring back faded colour")
                                .checked(look.restore_colour)
                                .on_change(change(|look, on| look.restore_colour = on)),
                        )
                        .child(
                            Switch::new("web")
                                .label("Smaller, for websites and messages")
                                .checked(look.longest.is_some())
                                .on_change(change(|look, on| look.longest = on.then_some(WEB))),
                        )
                        .child(
                            Switch::new("backs")
                                .label("Include the backs")
                                .checked(look.backs)
                                .on_change(change(|look, on| look.backs = on)),
                        ),
                )
                .footer(
                    div().flex().justify_end().child(
                        Button::new("choose-where").primary().label("Choose a folder").on_click(move |_, window, cx| {
                            window.close_dialog(cx);
                            start.update(cx, |this, cx| this.make_copies(prints.clone(), cx));
                        }),
                    ),
                )
        });
    }

    fn make_copies(&mut self, prints: Vec<Item>, cx: &mut Context<Self>) {
        let look = self.look.clone();
        self.pick_folder("Put copies here", cx, move |this, folder, cx| {
            let (total, stop) = (prints.len(), Stop::default());
            if !this.start(Job { doing: "Making copies", done: 0, total, stop: stop.clone(), adds_prints: false }, cx) {
                return;
            }
            this.work(
                cx,
                move |tell| {
                    let (mut made, mut skipped, mut before) = (0, Vec::new(), 0);
                    for (batch, ids) in Self::by_batch(&prints) {
                        let made_here = finish::export(&batch, &ids, &folder, &look, &stop, &|done| {
                            tell(Step::Done(before + done, total))
                        })
                        .map_err(|error| error.to_string())?;
                        before += ids.len();
                        made += made_here.made;
                        skipped.extend(made_here.skipped);
                    }
                    let place = folder.file_name().unwrap_or(folder.as_os_str()).to_string_lossy().into_owned();
                    match skipped.first() {
                        None if made < total => Ok(format!("Stopped. Copied {made} of {total} prints to {place}.")),
                        None => Ok(format!("Copied {} to {place}.", count(made, "print"))),
                        Some(first) => Err(format!("Copied {made} of {total} prints to {place}. {first}")),
                    }
                },
                Self::heard_job,
            );
        });
    }

    pub(super) fn pick_folder(
        &mut self,
        prompt: &'static str,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, PathBuf, &mut Context<Self>) + 'static,
    ) {
        let picked = (self.setup.pick_folder)(prompt, cx);
        cx.spawn(async move |this, cx| {
            let picked = picked.await;
            let _ = this.update(cx, |this, cx| match picked {
                Ok(Some(folder)) => then(this, folder, cx),
                Ok(None) => {}
                Err(problem) => this.complain(problem, cx),
            });
        })
        .detach();
    }

    // The second copy

    pub(super) fn offer_second_copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.setup.second_copy.clone().unwrap_or_default();
        let kept = !now.is_empty();
        let problem = match &self.second_copy {
            SecondCopy::Trouble(problem) => Some(problem.clone()),
            _ => None,
        };
        let place = cx.new(|cx| InputState::new(window, cx).placeholder("/run/media/you/Backup or server:Photos"));
        place.update(cx, |input, cx| input.set_value(now, window, cx));
        let this = cx.entity();
        window.open_dialog(cx, move |dialog, _, cx| {
            let (pick, keep, stop) = (this.clone(), this.clone(), this.clone());
            let (typed, wanted) = (place.clone(), place.clone());
            let keep_typed = Rc::new(move |_: &mut Window, cx: &mut App| {
                let place = wanted.read(cx).value().trim().to_owned();
                keep.update(cx, |this, cx| this.keep_second_copy(Some(place), cx));
                true
            });
            dialog
                .title("Keep a second copy")
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_4()
                        .child(div().text_sm().text_color(cx.theme().muted_foreground).child(
                            "If this drive fails, everything on it is gone. Shoebox can keep a checked copy on another drive or a server, and bring it up to date after every stack.",
                        ))
                        .children(problem.clone().map(|problem| {
                            div()
                                .flex()
                                .gap_2()
                                .text_sm()
                                .child(icon("triangle-alert").size_4().flex_none().mt_0p5().text_color(cx.theme().warning))
                                .child(div().flex_1().min_w_0().child(problem))
                        }))
                        .child(
                            div().flex().gap_2().child(div().flex_1().child(Input::new(&place))).child(
                                Button::new("pick").outline().label("Browse").on_click(move |_, window, cx| {
                                    let typed = typed.clone();
                                    let window = window.window_handle();
                                    pick.update(cx, |this, cx| {
                                        this.pick_folder("Keep a copy here", cx, move |_, folder, cx| {
                                            let text = folder.to_string_lossy().into_owned();
                                            cx.defer(move |cx| {
                                                let _ = window.update(cx, |_, window, cx| {
                                                    typed.update(cx, |input, cx| input.set_value(text, window, cx));
                                                });
                                            });
                                        });
                                    });
                                }),
                            ),
                        ),
                )
                .on_ok({
                    let keep = keep_typed.clone();
                    move |_, window, cx| keep(window, cx)
                })
                .footer(
                    div()
                        .flex()
                        .justify_end()
                        .gap_2()
                        .when(kept, |footer| {
                            footer.child(Button::new("stop-copy").ghost().label("Stop keeping one").on_click(
                                move |_, window, cx| {
                                    window.close_dialog(cx);
                                    stop.update(cx, |this, cx| this.keep_second_copy(None, cx));
                                },
                            ))
                        })
                        .child(Button::new("keep-copy").primary().label("Start copying").on_click(
                            move |_, window, cx| {
                                keep_typed(window, cx);
                                window.close_dialog(cx);
                            },
                        )),
                )
        });
    }

    fn keep_second_copy(&mut self, place: Option<String>, cx: &mut Context<Self>) {
        if let Some(text) = &place
            && CopyPlace::read(text).is_none()
        {
            return self.complain(
                "Choose a folder for the second copy, or type a server and folder such as server:Photos.",
                cx,
            );
        }
        if let Err(error) = (self.setup.remember_second_copy)(place.as_deref()) {
            return self.complain(error, cx);
        }
        self.setup.second_copy = place;
        match &self.copying {
            // It picks up the new place once it has let go of the old one.
            Some(copying) => copying.stop(),
            None => {
                self.second_copy = SecondCopy::None;
                self.copy_again(Duration::ZERO, cx);
            }
        }
        cx.notify();
    }

    /// Something changed, so the second copy is behind. Bring it up to date shortly.
    pub(super) fn copy_soon(&mut self, cx: &mut Context<Self>) {
        self.copy_again(SETTLE, cx);
    }

    fn copy_again(&mut self, after: Duration, cx: &mut Context<Self>) {
        if self.setup.second_copy.is_none() {
            return;
        }
        self.copy_round += 1;
        let round = self.copy_round;
        if self.copying.is_none() {
            self.second_copy = SecondCopy::Waiting;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(after).await;
            let _ = this.update(cx, |this, cx| {
                // Only the latest change starts a copy, and never while a stack is feeding.
                if this.copy_round == round && this.progress.is_none() {
                    this.copy_now(cx);
                }
            });
        })
        .detach();
    }

    fn copy_now(&mut self, cx: &mut Context<Self>) {
        let place = self.setup.second_copy.as_deref().and_then(CopyPlace::read);
        let (Some(archive), Some(place)) = (self.archive.clone(), place) else { return };
        if self.copying.is_some() || self.ejecting {
            return self.copy_soon(cx);
        }
        let stop = Stop::default();
        self.copying = Some(stop.clone());
        self.second_copy = SecondCopy::Copying { done: 0, total: 0 };
        self.work(
            cx,
            move |tell| {
                copies::copy(&archive, &place, &stop, &mut |done, total| tell(Step::Done(done, total)))
                    .map(|_| String::new())
                    .map_err(|error| error.to_string())
            },
            |this, step, cx| {
                let stopped = this.copying.as_ref().is_some_and(Stop::is_wanted);
                this.second_copy = match step {
                    Step::Done(done, total) => SecondCopy::Copying { done, total },
                    Step::Now(_) => return,
                    Step::Finished(_) if stopped => SecondCopy::None,
                    Step::Finished(Ok(_)) => SecondCopy::Good,
                    Step::Finished(Err(problem)) => SecondCopy::Trouble(problem),
                };
                if !matches!(this.second_copy, SecondCopy::Copying { .. }) {
                    this.copying = None;
                }
                if stopped && this.copying.is_none() {
                    this.copy_again(Duration::ZERO, cx);
                }
                cx.notify();
            },
        );
    }

    /// One line under "saved" that says how safe everything is.
    pub(super) fn safety(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let (picture, colour, text) = match &self.second_copy {
            SecondCopy::None => ("triangle-alert", theme.warning, "Only one copy".to_owned()),
            SecondCopy::Waiting => ("copy", theme.muted_foreground, "Second copy due".to_owned()),
            SecondCopy::Copying { total: 0, .. } => ("copy", theme.muted_foreground, "Checking the copy…".to_owned()),
            SecondCopy::Copying { done, total } => {
                ("copy", theme.muted_foreground, format!("Copying {done} of {total}"))
            }
            SecondCopy::Good => ("copy-check", theme.success, "Second copy up to date".to_owned()),
            SecondCopy::Trouble(_) => ("triangle-alert", theme.warning, "Second copy needs you".to_owned()),
        };
        let why = match &self.second_copy {
            SecondCopy::Trouble(problem) => problem.clone(),
            SecondCopy::None => "Keep a second copy on another drive or a server".into(),
            _ => self.setup.second_copy.clone().unwrap_or_default(),
        };
        div()
            .flex()
            .items_center()
            .gap_2()
            .text_sm()
            .child(icon(picture).size_4().flex_none().text_color(colour))
            .child(div().flex_1().min_w_0().truncate().child(text))
            .child(
                Button::new("second-copy")
                    .ghost()
                    .xsmall()
                    .map(|button| match self.second_copy {
                        SecondCopy::None => button.label("Add one"),
                        _ => button.icon(icon("ellipsis")),
                    })
                    .tooltip(why)
                    .on_click(cx.listener(|this, _, window, cx| this.offer_second_copy(window, cx))),
            )
    }

    // Photos from other people

    pub(super) fn bring_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let window = window.window_handle();
        self.pick_folder("Bring in photos", cx, move |_, folder, cx| {
            let looking = cx.background_executor().spawn({
                let folder = folder.clone();
                async move { bring::look(&folder) }
            });
            cx.spawn(async move |this, cx| {
                let found = looking.await;
                let _ = window.update(cx, |_, window, cx| {
                    this.update(cx, |this, cx| match found {
                        Ok(found) if found.is_empty() => this.complain("There are no pictures in that folder.", cx),
                        Ok(found) => this.offer_to_bring(folder, found, window, cx),
                        Err(error) => this.complain(error.to_string(), cx),
                    })
                });
            })
            .detach();
        });
    }

    fn offer_to_bring(&mut self, folder: PathBuf, found: Vec<Found>, window: &mut Window, cx: &mut Context<Self>) {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Batch name"));
        let from = cx.new(|cx| InputState::new(window, cx).placeholder("Auntie Jean"));
        let suggested = folder.file_name().unwrap_or_default().to_string_lossy().into_owned();
        name.update(cx, |input, cx| input.set_value(suggested, window, cx));
        let backs = found.iter().filter(|found| found.back.is_some()).count();
        let what = match backs {
            0 => format!("{} found.", count(found.len(), "picture")),
            _ => format!("{} found, {backs} with a back.", count(found.len(), "picture")),
        };
        let (this, found) = (cx.entity(), Rc::new(found));
        window.open_dialog(cx, move |dialog, _, cx| {
            let (this, found, called, whose) = (this.clone(), found.clone(), name.clone(), from.clone());
            let label = |text: &'static str| div().text_sm().child(text);
            let bring = Rc::new(move |_: &mut Window, cx: &mut App| {
                let (name, from) = (called.read(cx).value().to_string(), whose.read(cx).value().to_string());
                this.update(cx, |this, cx| this.bring(&name, from, found.clone(), cx));
                true
            });
            dialog
                .title("Bring in photos")
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(div().text_sm().text_color(cx.theme().muted_foreground).child(format!(
                            "{what} They are copied exactly as they are, and the originals aren't touched. Anything that's already here is left out."
                        )))
                        .child(label("Call this batch"))
                        .child(Input::new(&name))
                        .child(label("Whose photos are they?"))
                        .child(Input::new(&from)),
                )
                .on_ok({
                    let bring = bring.clone();
                    move |_, window, cx| bring(window, cx)
                })
                .footer(div().flex().justify_end().child(
                    Button::new("bring").primary().label("Bring them in").on_click(move |_, window, cx| {
                        bring(window, cx);
                        window.close_dialog(cx);
                    }),
                ))
        });
    }

    fn bring(&mut self, name: &str, from: String, found: Rc<Vec<Found>>, cx: &mut Context<Self>) {
        let Some(archive) = self.archive.clone() else { return };
        let (total, stop) = (found.len(), Stop::default());
        if !self.start(Job { doing: "Bringing in photos", done: 0, total, stop: stop.clone(), adds_prints: true }, cx) {
            return;
        }
        let made = archive.create(name).and_then(|batch| {
            // It may be a batch that already belongs to someone.
            if !from.trim().is_empty() && batch.log().from.is_empty() {
                batch.belongs_to(&from)?;
            }
            Ok(batch)
        });
        let batch = match made {
            Ok(batch) => batch,
            Err(error) => {
                self.job = None;
                return self.complain(error.to_string(), cx);
            }
        };
        let folder = batch.folder().to_owned();
        self.reload(cx);
        self.place = Some(Place::Batch(folder.clone()));
        self.refresh(cx);
        let Some(batch) = self.batch().cloned() else {
            self.job = None;
            return;
        };
        let upright = self.upright.clone();
        let found: Vec<Found> = found.to_vec();
        self.work(
            cx,
            move |tell| {
                let done = AtomicUsize::new(0);
                let added = |_| tell(Step::Done(done.fetch_add(1, Ordering::Relaxed) + 1, total));
                let brought = bring::bring(&archive, &batch, &found, upright.as_deref(), &stop, &added)
                    .map_err(|error| error.to_string())?;
                let stopped = if stop.is_wanted() { "Stopped. " } else { "" };
                let mut text = format!("{stopped}Brought in {}.", count(brought.added, "picture"));
                if brought.already_here > 0 {
                    text += &format!(" {} were already here.", brought.already_here);
                }
                match brought.skipped.first() {
                    None => Ok(text),
                    Some(first) => Err(format!("{text} {} left out: {first}", brought.skipped.len())),
                }
            },
            |this, step, cx| {
                let finished = matches!(step, Step::Finished(_));
                this.heard_job(step, cx);
                this.refresh(cx);
                if finished {
                    this.copy_soon(cx);
                }
            },
        );
    }
}
