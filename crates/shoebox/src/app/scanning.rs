//! Feeding a stack, and what is said about it afterwards.

use super::*;

impl Shoebox {
    /// A stack is feeding, or photos are being brought in: both hand out the next numbers.
    pub(super) fn cannot_scan(&self) -> bool {
        self.progress.is_some() || self.ejecting || self.job.as_ref().is_some_and(|job| job.adds_prints)
    }

    pub(super) fn scan(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(archive), Some(batch), false) = (self.archive.clone(), self.batch().cloned(), self.cannot_scan())
        else {
            return;
        };
        self.keep_details(cx);
        let stop = Stop::default();
        let folder = batch.folder().to_owned();
        (self.progress, self.message, self.open, self.shown) =
            (Some(Progress { folder, stop: stop.clone(), ..Progress::default() }), None, None, Shown::All);
        self.selected.clear();
        self.fresh.clear();
        window.focus(&self.focus, cx);
        self.refresh(cx);
        let (events, incoming) = async_channel::unbounded();
        (self.setup.start)(archive, batch, self.upright.clone(), stop, events);
        cx.spawn(async move |this, cx| {
            while let Ok(event) = incoming.recv().await {
                if this.update(cx, |this, cx| this.heard(event, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    pub(super) fn heard(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Fed(fed) => {
                if let Some(progress) = &mut self.progress {
                    progress.fed = fed;
                }
            }
            Event::Saved(print) => {
                if let Some(progress) = &mut self.progress {
                    progress.saved += 1;
                }
                self.fresh.insert(print.id.clone());
                self.refresh(cx);
                let here = self.batch().map(|batch| batch.folder().to_owned());
                if self.open.is_none()
                    && self.progress.as_ref().is_some_and(|progress| Some(&progress.folder) == here.as_ref())
                {
                    let last = self.items.len().div_ceil(self.columns).saturating_sub(1);
                    self.scroll.scroll_to_item(last, ScrollStrategy::Top);
                }
            }
            Event::Finished(outcome) => {
                self.progress = None;
                // Copies may have finished meanwhile, and that shouldn't go unsaid.
                let meanwhile = self.message.take();
                let mut message = Self::sum_up(&outcome);
                if let Some(meanwhile) = meanwhile {
                    message.text = format!("{} {}", message.text, meanwhile.text).into();
                    message.trouble |= meanwhile.trouble;
                }
                self.message = Some(message);
                self.changed(cx);
                self.close_if_done(cx);
            }
        }
        cx.notify();
    }

    pub(super) fn sum_up(outcome: &Outcome) -> Message {
        let mut parts = Vec::new();
        if outcome.saved > 0 {
            parts.push(format!("{} saved.", count(outcome.saved, "print")));
        }
        parts.extend(outcome.problem.clone());
        if outcome.dusty > 0 {
            parts.push(format!(
                "Dust drew a faint line on {}. Copies you make get it mended.",
                if outcome.dusty == outcome.saved { "all of them".into() } else { outcome.dusty.to_string() }
            ));
            parts.push(if outcome.wipe.is_empty() {
                "Wipe both strips of glass before the next stack.".into()
            } else {
                format!("Wipe {}.", outcome.wipe.join(", and "))
            });
        }
        Message {
            text: parts.join(" ").into(),
            trouble: outcome.problem.is_some() || outcome.dusty > 0,
            undo: false,
            show_marked: outcome.dusty > 0,
        }
    }
}
