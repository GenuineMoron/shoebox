//! What's on the drive, and which part of it is on show.

use super::*;

impl Shoebox {
    pub(super) fn reload(&mut self, cx: &mut Context<Self>) {
        self.ejected = false;
        self.can_eject = (self.setup.eject)().is_some();
        let opened = (self.setup.open)().and_then(|archive| {
            let drive = |error: std::io::Error| Problem::Drive(error.to_string());
            if self.archive.as_ref().is_none_or(|held| held.root() != archive.root()) {
                self.hold = Some(archive.hold().map_err(drive)?);
            }
            let (batches, problems) = archive.look().map_err(drive)?;
            Ok((archive, batches, problems))
        });
        match opened {
            Ok((archive, batches, problems)) => {
                self.archive = Some(archive);
                self.problem = None;
                self.adopt(batches);
                if !problems.is_empty() {
                    self.complain(problems.join(" "), cx);
                }
                let still_there = |place: &Place| matches!(place, Place::Batch(folder) if self.batches.iter().any(|batch| batch.folder() == folder));
                if !self.place.as_ref().is_some_and(still_there) {
                    self.place = self.batches.first().map(|batch| Place::Batch(batch.folder().into()));
                }
            }
            Err(problem) => {
                self.problem = Some(problem);
                self.let_go();
            }
        }
        self.form.learn(&self.batches);
        self.changed(cx);
    }

    fn let_go(&mut self) {
        (self.archive, self.hold, self.place, self.open, self.message) = (None, None, None, None, None);
        self.batches.clear();
        self.undo.clear();
    }

    /// Take on the batches on the drive, keeping the ones already in use: a scan may be adding to one.
    pub(super) fn adopt(&mut self, batches: Vec<Batch>) {
        let known = std::mem::take(&mut self.batches);
        let keep = |fresh: Batch| match known.iter().find(|batch| batch.folder() == fresh.folder()) {
            Some(batch) if batch.reread().is_ok() => batch.clone(),
            _ => Arc::new(fresh),
        };
        self.batches = batches.into_iter().map(keep).collect();
    }

    pub(super) fn batch(&self) -> Option<&Arc<Batch>> {
        let Some(Place::Batch(folder)) = &self.place else {
            return None;
        };
        self.batches.iter().find(|batch| batch.folder() == folder)
    }

    pub(super) fn removed(&self) -> bool {
        self.place == Some(Place::Removed)
    }

    /// Work out again which prints are on show.
    pub(super) fn refresh(&mut self, cx: &mut Context<Self>) {
        let from = |batch: &Arc<Batch>, prints: &[Print], wanted: &dyn Fn(&Print) -> bool| -> Vec<Item> {
            let wanted = prints.iter().filter(|print| wanted(print));
            wanted.map(|print| Item { batch: batch.clone(), print: print.clone() }).collect()
        };
        self.items = match &self.place {
            Some(Place::Removed) => {
                self.batches.iter().flat_map(|batch| from(batch, &batch.log().removed, &|_| true)).collect()
            }
            Some(Place::Found) => {
                let words = self.find.read(cx).value().to_lowercase();
                let words: Vec<&str> = words.split_whitespace().collect();
                let find = |batch: &Arc<Batch>| {
                    let log = batch.log();
                    // Someone may be changing the very word that found it, so don't whisk it away.
                    let in_hand = |id: &String| self.selected.contains(id) || self.open.as_ref() == Some(id);
                    from(batch, &log.prints, &|print| in_hand(&print.id) || matches(print, &log.name, &words))
                };
                self.batches.iter().flat_map(find).collect()
            }
            _ => self.batch().map_or_else(Vec::new, |batch| {
                from(batch, &batch.log().prints, &|print| self.shown == Shown::All || !print.warnings.is_empty())
            }),
        };
        let ids: BTreeSet<_> = self.items.iter().map(|item| item.print.id.clone()).collect();
        self.selected.retain(|id| ids.contains(id));
        if self.open.as_ref().is_some_and(|id| !ids.contains(id)) {
            self.open = None;
        }
        self.straighten(cx);
        cx.notify();
    }

    /// Something on the drive changed.
    pub(super) fn changed(&mut self, cx: &mut Context<Self>) {
        self.refresh(cx);
        self.copy_soon(cx);
    }

    /// Turn prints upright that were scanned before anything could.
    pub(super) fn straighten(&mut self, cx: &mut Context<Self>) {
        let (Some(upright), false, Some(batch), None) =
            (self.upright.clone(), self.straightening, self.batch().cloned(), &self.progress)
        else {
            return;
        };
        let waiting: Vec<_> = batch
            .log()
            .prints
            .iter()
            .filter(|print| !print.upright)
            .map(|print| {
                (
                    print.id.clone(),
                    batch.picture(&print.front, false),
                    print.back.as_ref().map(|back| batch.picture(back, false)),
                )
            })
            .collect();
        if waiting.is_empty() {
            return;
        }
        self.straightening = true;
        cx.spawn(async move |this, cx| {
            for (id, front, back) in waiting {
                let upright = upright.clone();
                let (turn, back_turn) = cx
                    .background_executor()
                    .spawn(async move { (upright.turn_file(&front), back.map_or(0, |back| upright.turn_file(&back))) })
                    .await;
                let turned = batch.edit(std::slice::from_ref(&id), |print| {
                    if !print.upright {
                        (print.turn, print.back_turn, print.upright) = (turn, back_turn, true);
                    }
                });
                if turned.is_err() || this.update(cx, |this, cx| this.refresh(cx)).is_err() {
                    break;
                }
            }
            let _ = this.update(cx, |this, _| this.straightening = false);
        })
        .detach();
    }

    pub(super) fn go(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        if self.place == Some(Place::Found) {
            self.find.update(cx, |find, cx| find.set_value("", window, cx));
            self.before_find = None;
        }
        self.keep_details(cx);
        (self.place, self.shown, self.open, self.anchor) = (Some(place), Shown::All, None, None);
        self.message = None;
        self.selected.clear();
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        window.focus(&self.focus, cx);
        self.refresh(cx);
    }

    /// Show what matches Find, across every batch.
    pub(super) fn look_for(&mut self, cx: &mut Context<Self>) {
        let looking = !self.find.read(cx).value().trim().is_empty();
        if looking && self.place != Some(Place::Found) {
            self.keep_details(cx);
            self.before_find = self.place.replace(Place::Found);
        } else if !looking && self.place == Some(Place::Found) {
            self.place = self.before_find.take();
        }
        (self.open, self.anchor) = (None, None);
        self.selected.clear();
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        self.refresh(cx);
    }

    pub(super) fn show(&mut self, shown: Shown, cx: &mut Context<Self>) {
        self.shown = shown;
        self.selected.clear();
        self.refresh(cx);
    }

    pub(super) fn choose_folder(&mut self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.pick_folder("Keep prints here", cx, |this, folder, cx| match (this.setup.use_folder)(&folder) {
            Ok(()) => this.reload(cx),
            Err(error) => {
                this.problem = Some(Problem::Drive(error));
                cx.notify();
            }
        });
    }

    pub(super) fn eject(&mut self, cx: &mut Context<Self>) {
        let Some(eject) = (self.setup.eject)() else { return };
        self.keep_details(cx);
        self.ejecting = true;
        self.say("Letting go of the drive…", false, cx);
        // Writing out what's left can take a while.
        let ejected = cx.background_executor().spawn(async move { eject() });
        cx.spawn(async move |this, cx| {
            let ejected = ejected.await;
            let _ = this.update(cx, |this, cx| {
                this.ejecting = false;
                match ejected {
                    Ok(()) => {
                        this.let_go();
                        this.ejected = true;
                        this.refresh(cx);
                    }
                    Err(problem) => this.complain(problem, cx),
                }
            });
        })
        .detach();
    }
}
