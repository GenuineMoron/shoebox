//! Choosing prints, opening one, and the keyboard.

use super::*;

impl Shoebox {
    pub(super) fn clicked(&mut self, place: usize, event: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let Some(id) = self.items.get(place).map(|item| item.print.id.clone()) else {
            return;
        };
        let keys = event.modifiers();
        if event.click_count() == 2 {
            return self.open_print(id, window, cx);
        }
        if keys.shift
            && let Some(anchor) = self.anchor.as_ref().and_then(|anchor| self.place_of(anchor))
        {
            let range = anchor.min(place)..=anchor.max(place);
            self.selected = self.items[range].iter().map(|item| item.print.id.clone()).collect();
        } else if keys.secondary(cx) {
            self.toggle(place, cx);
        } else {
            self.anchor = Some(id.clone());
            self.selected = [id].into();
        }
        cx.notify();
    }

    pub(super) fn toggle(&mut self, place: usize, cx: &mut Context<Self>) {
        let Some(id) = self.items.get(place).map(|item| item.print.id.clone()) else {
            return;
        };
        self.anchor = Some(id.clone());
        if !self.selected.remove(&id) {
            self.selected.insert(id);
        }
        cx.notify();
    }

    pub(super) fn select_all(&mut self, cx: &mut Context<Self>) {
        self.selected = self.items.iter().map(|item| item.print.id.clone()).collect();
        cx.notify();
    }

    pub(super) fn open_print(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.keep_details(cx);
        self.selected = [id.clone()].into();
        self.anchor = Some(id.clone());
        self.open = Some(id);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(super) fn close_print(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.keep_details(cx);
        self.open = None;
        if let Some(place) = self.anchor.as_ref().and_then(|anchor| self.place_of(anchor)) {
            self.scroll.scroll_to_item(place / self.columns, ScrollStrategy::Center);
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(super) fn step(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let writing = self.form.focused(window, cx);
        let next = self
            .open
            .as_ref()
            .and_then(|open| self.place_of(open))
            .and_then(|place| self.items.get(place.checked_add_signed(by)?))
            .map(|item| item.print.id.clone());
        match next {
            Some(id) => self.open_print(id, window, cx),
            None => self.keep_details(cx),
        }
        if let Some(place) = writing {
            self.form.focus(place, window, cx);
        }
    }

    pub(super) fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keys = event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();
        if self.name.focus_handle(cx).is_focused(window) {
            if key == "escape" {
                self.naming = None;
                window.focus(&self.focus, cx);
            }
            return;
        }
        if self.find.focus_handle(cx).is_focused(window) {
            if key == "escape" {
                self.find.update(cx, |find, cx| find.set_value("", window, cx));
                self.look_for(cx);
                window.focus(&self.focus, cx);
            }
            return;
        }
        if self.form.focused(window, cx).is_some() {
            if key == "escape" {
                window.focus(&self.focus, cx);
            }
            return;
        }
        let last = self.items.len().saturating_sub(1);
        match (key, keys.secondary(cx)) {
            ("z", true) => self.undo(cx),
            ("f", true) => self.find.update(cx, |find, cx| find.focus(window, cx)),
            ("a", true) if self.open.is_none() => self.select_all(cx),
            ("i", false) if self.open.is_none() => self.form.shown = !self.form.shown,
            ("delete" | "backspace", _) => self.remove(cx),
            ("r", false) => self.turn(if keys.shift { 3 } else { 1 }, cx),
            ("escape", _) if self.open.is_some() => self.close_print(window, cx),
            ("escape", _) => self.selected.clear(),
            ("f", false) if self.open.is_some() => {
                self.sides = if self.sides == Sides::Front { Sides::Back } else { Sides::Front }
            }
            ("left" | "up", _) if self.open.is_some() => self.step(-1, window, cx),
            ("right" | "down", _) if self.open.is_some() => self.step(1, window, cx),
            ("space" | "enter", _) => match (&self.open, self.selected.first().cloned()) {
                (Some(_), _) => self.close_print(window, cx),
                (None, Some(id)) => self.open_print(id, window, cx),
                _ => {}
            },
            ("left" | "right" | "up" | "down", _) if !self.items.is_empty() => {
                let place = match (self.anchor.as_ref().and_then(|anchor| self.place_of(anchor)), key) {
                    (None, _) => 0,
                    (Some(place), "left") => place.saturating_sub(1),
                    (Some(place), "right") => (place + 1).min(last),
                    (Some(place), "up") => place.checked_sub(self.columns).unwrap_or(place),
                    (Some(place), _) => Some(place + self.columns).filter(|place| *place <= last).unwrap_or(place),
                };
                let id = self.items[place].print.id.clone();
                self.anchor = Some(id.clone());
                self.selected = [id].into();
                self.scroll.scroll_to_item(place / self.columns, ScrollStrategy::Center);
            }
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }
}
