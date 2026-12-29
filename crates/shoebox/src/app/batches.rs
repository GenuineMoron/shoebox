//! Making, naming and deleting batches.

use super::*;

impl Shoebox {
    pub(super) fn start_naming(&mut self, naming: Naming, window: &mut Window, cx: &mut Context<Self>) {
        let current = match &naming {
            Naming::New | Naming::NewForChosen => String::new(),
            Naming::Rename(folder) => self
                .batches
                .iter()
                .find(|batch| batch.folder() == folder)
                .map(|batch| batch.log().name.clone())
                .unwrap_or_default(),
        };
        self.naming = Some(naming);
        self.name.update(cx, |input, cx| {
            input.set_value(current, window, cx);
            input.focus(window, cx);
        });
        cx.notify();
    }

    pub(super) fn finish_naming(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().trim().to_owned();
        let Some(naming) = self.naming.take() else {
            return;
        };
        if name.is_empty() {
            return cx.notify();
        }
        let moving = matches!(naming, Naming::NewForChosen);
        let done = match naming {
            Naming::New | Naming::NewForChosen => self
                .archive
                .as_ref()
                .map(|archive| archive.create(&name))
                .transpose()
                .map(|batch| batch.map(|batch| batch.folder().to_owned())),
            Naming::Rename(folder) => self
                .batches
                .iter()
                .find(|batch| batch.folder() == folder)
                .map(|batch| batch.rename(&name))
                .transpose()
                .map(|_| Some(folder)),
        };
        match done {
            Ok(Some(folder)) if moving => {
                let batches = self.archive.as_ref().and_then(|archive| archive.batches().ok());
                self.adopt(batches.unwrap_or_default());
                self.refresh(cx);
                self.move_to(&folder, cx);
            }
            Ok(Some(folder)) => {
                self.place = Some(Place::Batch(folder));
                self.message = None;
                self.selected.clear();
                self.open = None;
                self.reload(cx);
            }
            Ok(None) => {}
            Err(error) => self.complain(error.to_string(), cx),
        }
        window.focus(&self.focus, cx);
    }

    pub(super) fn delete_batch(&mut self, cx: &mut Context<Self>) {
        let (Some(archive), Some(batch)) = (&self.archive, self.batch()) else {
            return;
        };
        match archive.delete(batch) {
            Ok(()) => {
                self.place = None;
                self.reload(cx);
            }
            Err(error) => self.complain(error.to_string(), cx),
        }
    }
}
