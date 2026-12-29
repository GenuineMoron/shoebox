//! How the parts fit together, and what shows when there is nothing to show.

use super::*;

impl Shoebox {
    fn notice(
        &self,
        name: &str,
        title: impl Into<SharedString>,
        words: impl Into<SharedString>,
        buttons: Vec<Button>,
        cx: &App,
    ) -> AnyElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_3()
            .pb_8()
            .child(icon(name).size(px(44.)).text_color(cx.theme().muted_foreground))
            .child(div().text_xl().font_weight(gpui_kit::FontWeight::SEMIBOLD).child(title.into()))
            .child(div().max_w(px(440.)).text_center().text_color(cx.theme().muted_foreground).child(words.into()))
            .when(!buttons.is_empty(), |notice| notice.child(div().mt_2().flex().gap_2().children(buttons)))
            .into_any_element()
    }

    /// Someone wants to close the window. A second copy can stop anywhere and carry on next time,
    /// but a stack or a batch of photos coming in should end tidily.
    pub(super) fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.keep_details(cx);
        if self.closing || (self.progress.is_none() && self.job.is_none()) {
            return true;
        }
        let this = cx.entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let this = this.clone();
            dialog
                .confirm()
                .title("Shoebox is still working")
                .description("It can stop now, finish saving what it has, and then close.")
                .ok_text("Stop and close")
                .cancel_text("Keep going")
                .on_ok(move |_, _, cx| {
                    this.update(cx, |this, cx| {
                        this.closing = true;
                        for stop in [this.progress.as_ref().map(|it| &it.stop), this.job.as_ref().map(|it| &it.stop)] {
                            stop.into_iter().for_each(Stop::stop);
                        }
                        this.close_if_done(cx);
                    });
                    true
                })
        });
        false
    }

    pub(super) fn close_if_done(&mut self, cx: &mut Context<Self>) {
        if self.closing && self.progress.is_none() && self.job.is_none() {
            cx.quit();
        }
    }

    fn main_area(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let again = |cx: &mut Context<Self>| {
            Button::new("again").primary().label("Try again").on_click(cx.listener(|this, _, _, cx| this.reload(cx)))
        };
        if self.ejected {
            let button = again(cx).label("Open it again");
            return self.notice(
                "eject",
                "Safe to unplug",
                "Everything is saved. Plug the drive back in to carry on.",
                vec![button],
                cx,
            );
        }
        match self.problem.clone() {
            Some(Problem::NoFolder) => {
                let button =
                    Button::new("choose").primary().label("Choose a folder").on_click(cx.listener(Self::choose_folder));
                return self.notice(
                    "images",
                    "Where should your prints live?",
                    "Pick a folder with plenty of room. A thousand prints, front and back, take about 17 GB.",
                    vec![button],
                    cx,
                );
            }
            Some(Problem::Drive(problem)) => {
                let other = Button::new("other")
                    .outline()
                    .label("Use another folder")
                    .on_click(cx.listener(Self::choose_folder));
                let buttons = vec![again(cx), other];
                return self.notice("hard-drive", "Can't reach your prints", problem, buttons, cx);
            }
            None => {}
        }
        if self.place.is_none() {
            let button = Button::new("first-batch")
                .primary()
                .label("New batch")
                .on_click(cx.listener(|this, _, window, cx| this.start_naming(Naming::New, window, cx)));
            return self.notice(
                "images",
                "Start with one album",
                "A batch is one album, box or envelope. Keeping them apart helps date the photos later.",
                vec![button],
                cx,
            );
        }
        if let Some(item) =
            self.open.as_ref().and_then(|open| self.items.iter().find(|item| item.print.id == *open)).cloned()
        {
            return self.viewer(item, window, cx).into_any_element();
        }
        let empty = self.items.is_empty();
        let writing = self.form.shown && !self.selected.is_empty() && !self.removed();
        let details = writing.then(|| {
            let details = self.details(cx);
            details.flex_none().px(px(PAD)).py_3().border_t_1().border_color(cx.theme().border)
        });
        let header = self.header(window.viewport_size().width > WIDE, cx).into_any_element();
        let content = match (empty, self.removed()) {
            (false, _) => self.grid(window, cx).into_any_element(),
            (true, true) => self.notice(
                "trash",
                "Nothing removed",
                "Prints you remove wait here until you delete them for good.",
                Vec::new(),
                cx,
            ),
            (true, false) if self.place == Some(Place::Found) => {
                self.notice("search", "Nothing found", "Try fewer words, a name, a place or a year.", Vec::new(), cx)
            }
            (true, false) if self.progress.is_some() => {
                self.notice("scan-line", "Feeding", "Prints appear here as they are saved.", Vec::new(), cx)
            }
            (true, false) => self.notice(
                "scan-line",
                "Ready for the first stack",
                format!("{HOW_TO_LOAD}. Then press Scan stack."),
                Vec::new(),
                cx,
            ),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .child(div().flex_1().min_h_0().child(content))
            .children(details)
            .into_any_element()
    }
}

impl Render for Shoebox {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        cx.defer_in(window, |this, window, cx| this.follow(window, cx));
        let main = self.main_area(window, cx);
        let side = self.side(cx).into_any_element();
        let dock = self.has_dock().then(|| self.dock(cx).into_any_element());
        let theme = cx.theme();
        div()
            .id("shoebox")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(
                TitleBar::new()
                    .on_close_window(cx.listener(|this, _, window, cx| {
                        if this.may_close(window, cx) {
                            window.remove_window();
                        }
                    }))
                    .child(div().text_sm().text_color(theme.muted_foreground).child("Shoebox")),
            )
            .child(
                div().flex_1().min_h_0().flex().child(side).child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .flex_col()
                        .child(div().flex_1().min_h_0().child(main))
                        .children(dock),
                ),
            )
    }
}
