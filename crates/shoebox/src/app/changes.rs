//! Everything that changes prints, and undoing it.

use super::*;

impl Shoebox {
    pub(super) fn remove(&mut self, cx: &mut Context<Self>) {
        self.keep_details(cx);
        let chosen = self.chosen();
        if chosen.is_empty() || self.removed() {
            return;
        }
        let next = self.open.as_ref().and_then(|open| {
            let place = self.place_of(open)?;
            self.items
                .get(place + 1)
                .or_else(|| self.items.get(place.checked_sub(1)?))
                .map(|item| item.print.id.clone())
        });
        let groups = Self::by_batch(&chosen);
        for (batch, ids) in &groups {
            if let Err(error) = batch.remove(ids) {
                self.refresh(cx);
                return self.complain(error.to_string(), cx);
            }
        }
        if self.open.is_some() {
            self.open = next;
        }
        self.undo.push(Undo::Remove(groups));
        self.changed(cx);
        self.say(format!("Removed {}.", count(chosen.len(), "print")), true, cx);
    }

    pub(super) fn restore(&mut self, cx: &mut Context<Self>) {
        let chosen = self.chosen();
        let chosen = if chosen.is_empty() { self.items.clone() } else { chosen };
        for (batch, ids) in Self::by_batch(&chosen) {
            if let Err(error) = batch.restore(&ids) {
                return self.complain(error.to_string(), cx);
            }
        }
        self.changed(cx);
        self.say(format!("Put {} back.", count(chosen.len(), "print")), false, cx);
    }

    pub(super) fn empty_removed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (this, total) = (cx.entity(), self.items.len());
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let this = this.clone();
            dialog
                .confirm()
                .title(format!("Delete {} for good?", count(total, "print")))
                .description("Their scans come off the drive and can't be brought back.")
                .ok_text("Delete")
                .ok_variant(ButtonVariant::Danger)
                .cancel_text("Keep")
                .on_ok(move |_, _, cx| {
                    this.update(cx, |this, cx| {
                        let failed = this.batches.iter().find_map(|batch| batch.empty_removed().err());
                        this.undo.retain(|step| !matches!(step, Undo::Remove(_)));
                        this.changed(cx);
                        match failed {
                            Some(error) => this.complain(error.to_string(), cx),
                            None => this.say(format!("Deleted {}.", count(total, "print")), false, cx),
                        }
                    });
                    true
                })
        });
    }

    pub(super) fn turn(&mut self, by: u8, cx: &mut Context<Self>) {
        if self.removed() {
            return;
        }
        let back = self.open.is_some() && self.sides == Sides::Back;
        self.edit(self.chosen(), cx, |print| {
            let turn = if back { &mut print.back_turn } else { &mut print.turn };
            *turn = (*turn + by) % 4;
            print.upright = true;
        });
    }

    /// Change what is known about some prints, in a way that can be undone.
    pub(super) fn edit(&mut self, prints: Vec<Item>, cx: &mut Context<Self>, change: impl Fn(&mut Print)) {
        if prints.is_empty() {
            return;
        }
        for (batch, ids) in Self::by_batch(&prints) {
            if let Err(error) = batch.edit(&ids, &change) {
                return self.complain(error.to_string(), cx);
            }
        }
        self.undo.push(Undo::Edit(prints));
        // The button in the dock belongs to whatever came before this.
        if let Some(message) = &mut self.message {
            message.undo = false;
        }
        self.form.learn(&self.batches);
        self.changed(cx);
    }

    pub(super) fn move_to(&mut self, folder: &Path, cx: &mut Context<Self>) {
        self.keep_details(cx);
        let away = self.batches.iter().find(|batch| batch.folder() == folder).cloned();
        let Some(away) = away else { return };
        let chosen = self.chosen();
        let homes = Self::by_batch(&chosen);
        if let Err(error) = homes.iter().try_for_each(|(home, ids)| home.give(ids, &away)) {
            self.complain(error.to_string(), cx);
        } else {
            self.open = None;
            self.say(format!("Moved {} to {}.", count(chosen.len(), "print"), away.log().name), true, cx);
            self.undo.push(Undo::Move { away, homes });
        }
        self.changed(cx);
    }

    pub(super) fn undo(&mut self, cx: &mut Context<Self>) {
        let Some(step) = self.undo.pop() else { return };
        self.keep_details(cx);
        let (done, text) = match &step {
            Undo::Remove(groups) => (
                groups.iter().try_for_each(|(batch, ids)| batch.restore(ids)),
                format!("Put {} back.", count(groups.iter().map(|(_, ids)| ids.len()).sum(), "print")),
            ),
            Undo::Move { away, homes } => (
                homes.iter().try_for_each(|(home, ids)| away.give(ids, home)),
                format!("Put {} back.", count(homes.iter().map(|(_, ids)| ids.len()).sum(), "print")),
            ),
            Undo::Edit(prints) => (
                Self::by_batch(prints).iter().try_for_each(|(batch, ids)| {
                    batch.edit(ids, |print| {
                        if let Some(before) = prints.iter().find(|item| item.print.id == print.id) {
                            print.describe_as(&before.print);
                        }
                    })
                }),
                format!("Changed {} back.", count(prints.len(), "print")),
            ),
        };
        self.form.forget();
        self.form.learn(&self.batches);
        self.changed(cx);
        match done {
            Ok(()) => self.say(text, false, cx),
            Err(error) => self.complain(error.to_string(), cx),
        }
    }
}
