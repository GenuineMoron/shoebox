//! Batches, and where everything is saved.

use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};

use super::*;

impl Shoebox {
    pub(super) fn side(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted, border, background) = (theme.muted_foreground, theme.sidebar_border, theme.sidebar);
        let removed: usize = self.batches.iter().map(|batch| batch.log().removed.len()).sum();
        let naming_new = matches!(self.naming, Some(Naming::New | Naming::NewForChosen));
        let rows: Vec<AnyElement> = self.batches.clone().into_iter().map(|batch| self.batch_row(batch, cx)).collect();
        div()
            .w(SIDEBAR)
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .bg(background)
            .border_r_1()
            .border_color(border)
            .child(
                div()
                    .px_2()
                    .pt_2()
                    .child(Input::new(&self.find).small().prefix(icon("search").size_3p5()).cleanable(true)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .pl_4()
                    .pr_2()
                    .pt_3()
                    .pb_1()
                    .child(div().text_sm().text_color(muted).child("Batches"))
                    .child(self.add_menu(cx)),
            )
            .child(
                div()
                    .id("batches")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_2()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .when(naming_new, |list| list.child(div().py_1().child(Input::new(&self.name).small())))
                    .children(rows)
                    .when(removed > 0, |list| {
                        list.child(
                            self.row("removed", "Removed", removed, self.removed(), cx)
                                .mt_3()
                                .on_click(cx.listener(|this, _, window, cx| this.go(Place::Removed, window, cx))),
                        )
                    }),
            )
            .children(self.saved_where(cx))
    }

    fn add_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let busy = self.progress.is_some() || self.job.is_some();
        Button::new("add")
            .ghost()
            .small()
            .icon(icon("plus"))
            .tooltip("New batch, or bring in photos")
            .disabled(self.archive.is_none())
            .dropdown_menu(move |menu, _, _| {
                let (new, bring) = (this.clone(), this.clone());
                menu.item(PopupMenuItem::new("New batch").icon(icon("folder-plus")).on_click(move |_, window, cx| {
                    new.update(cx, |this, cx| this.start_naming(Naming::New, window, cx));
                }))
                .item(
                    PopupMenuItem::new("Bring in photos…")
                        .icon(icon("folder-down"))
                        .disabled(busy)
                        .on_click(move |_, window, cx| bring.update(cx, |this, cx| this.bring_in(window, cx))),
                )
            })
    }

    fn batch_row(&self, batch: Arc<Batch>, cx: &mut Context<Self>) -> AnyElement {
        let folder = batch.folder().to_owned();
        if matches!(&self.naming, Some(Naming::Rename(renaming)) if *renaming == folder) {
            return div().py_1().child(Input::new(&self.name).small()).into_any_element();
        }
        let (name, prints) = {
            let log = batch.log();
            (log.name.clone(), log.prints.len())
        };
        let current = self.place == Some(Place::Batch(folder.clone()));
        self.row(SharedString::from(folder.to_string_lossy().into_owned()), name, prints, current, cx)
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| match event.click_count() {
                2 => this.start_naming(Naming::Rename(folder.clone()), window, cx),
                _ => this.go(Place::Batch(folder.clone()), window, cx),
            }))
            .into_any_element()
    }

    fn row(
        &self,
        id: impl Into<gpui_kit::ElementId>,
        name: impl Into<SharedString>,
        total: usize,
        current: bool,
        cx: &App,
    ) -> gpui_kit::Stateful<Div> {
        let theme = cx.theme();
        let hover = theme.sidebar_accent;
        div()
            .id(id)
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .px_2()
            .h(px(32.))
            .rounded(theme.radius)
            .text_sm()
            .cursor_pointer()
            .when(current, |row| row.bg(hover))
            .when(!current, |row| row.hover(move |row| row.bg(hover.opacity(0.5))))
            .child(div().flex_1().min_w_0().truncate().child(name.into()))
            .child(div().text_xs().text_color(theme.muted_foreground).child(total.to_string()))
    }

    /// The answer to "is it saved, and where?", always in view.
    fn saved_where(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let archive = self.archive.as_ref()?;
        let theme = cx.theme();
        let (mut prints, mut bytes) = (0, 0);
        for batch in &self.batches {
            let log = batch.log();
            prints += log.prints.len();
            bytes += log.prints.iter().map(Print::bytes).sum::<u64>();
        }
        let free = archive.free_space();
        let room = if prints > 0 { free / (bytes / prints as u64).max(1) } else { free / 17_000_000 };
        let mut place = archive
            .root()
            .components()
            .rev()
            .take(2)
            .map(|part| part.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        place.reverse();
        let folder = archive.root().to_owned();
        Some(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .p_3()
                .border_t_1()
                .border_color(theme.sidebar_border)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_sm()
                        .child(icon("circle-check").size_4().text_color(theme.success))
                        .child(div().flex_1().child(if prints == 0 {
                            "Nothing saved yet".into()
                        } else {
                            format!("{} saved", count(prints, "print"))
                        }))
                        .when(prints > 0, |row| {
                            row.child(
                                Button::new("check-files")
                                    .ghost()
                                    .xsmall()
                                    .icon(icon("shield-check"))
                                    .tooltip("Check every file is exactly as it was saved")
                                    .disabled(self.job.is_some())
                                    .on_click(cx.listener(|this, _, _, cx| this.check_files(cx))),
                            )
                        })
                        .child(
                            Button::new("show-folder")
                                .ghost()
                                .xsmall()
                                .icon(icon("folder-open"))
                                .tooltip("Show the files")
                                .on_click(move |_, _, cx| cx.reveal_path(&folder)),
                        )
                        .when(Config::load().is_some_and(|config| config.drive.is_some()), |row| {
                            row.child(
                                Button::new("eject")
                                    .ghost()
                                    .xsmall()
                                    .icon(icon("eject"))
                                    .tooltip("Eject the drive")
                                    .disabled(self.busy())
                                    .on_click(cx.listener(|this, _, _, cx| this.eject(cx))),
                            )
                        }),
                )
                .child(div().text_xs().text_color(theme.muted_foreground).child(format!(
                    "{}{}",
                    if bytes > 0 { format!("{} on ", gigabytes(bytes)) } else { "Saving to ".into() },
                    place.join(" / ")
                )))
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(format!("Room for about {} more", thousands(room))),
                )
                .child(self.safety(cx)),
        )
    }
}

fn thousands(number: u64) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (place, digit) in digits.chars().enumerate() {
        if place > 0 && (digits.len() - place).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}
