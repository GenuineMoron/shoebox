//! The prints of a batch, and what can be done with the chosen ones.

use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};

use super::*;

impl Shoebox {
    pub(super) fn header(&mut self, wide: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let (title, all, marked, bytes) = match self.batch() {
            Some(batch) => {
                let log = batch.log();
                (
                    log.name.clone(),
                    log.prints.len(),
                    log.prints.iter().filter(|print| !print.warnings.is_empty()).count(),
                    log.prints.iter().map(Print::bytes).sum(),
                )
            }
            None => (
                if self.removed() { "Removed" } else { "Found" }.into(),
                self.items.len(),
                0,
                self.items.iter().map(|item| item.print.bytes()).sum(),
            ),
        };
        let chosen = self.selected.len();
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_4()
            .h(px(56.))
            .flex_none()
            .px(px(PAD))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap_3()
                    .min_w_0()
                    .child(div().text_lg().font_weight(gpui_kit::FontWeight::SEMIBOLD).truncate().child(title))
                    .child(div().text_sm().text_color(muted).flex_none().child(if all == 0 || (chosen > 0 && !wide) {
                        String::new()
                    } else {
                        format!("{}, {}", count(all, "print"), gigabytes(bytes))
                    })),
            )
            .child(if self.removed() {
                div()
                    .flex()
                    .gap_2()
                    .child(
                        Button::new("restore")
                            .outline()
                            .small()
                            .icon(icon("undo-2"))
                            .label(if chosen == 0 { "Put all back".into() } else { format!("Put {chosen} back") })
                            .disabled(all == 0)
                            .on_click(cx.listener(|this, _, _, cx| this.restore(cx))),
                    )
                    .child(
                        Button::new("empty")
                            .outline()
                            .small()
                            .label("Delete for good")
                            .disabled(all == 0)
                            .on_click(cx.listener(|this, _, window, cx| this.empty_removed(window, cx))),
                    )
            } else if chosen > 0 {
                self.actions(wide, cx).child(
                    Button::new("clear").ghost().small().icon(icon("x")).tooltip("Clear the selection (Esc)").on_click(
                        cx.listener(|this, _, _, cx| {
                            this.selected.clear();
                            cx.notify();
                        }),
                    ),
                )
            } else {
                div()
                    .flex()
                    .gap_1()
                    .when(all == 0 && self.progress.is_none() && self.job.is_none() && self.batch().is_some(), |bar| {
                        bar.child(
                            Button::new("delete-batch")
                                .ghost()
                                .small()
                                .icon(icon("trash"))
                                .label("Delete batch")
                                .on_click(cx.listener(|this, _, _, cx| this.delete_batch(cx))),
                        )
                    })
                    .when(all > 0, |bar| {
                        bar.child(self.copies_button(wide, cx)).child(
                            Button::new("select-all")
                                .ghost()
                                .small()
                                .label("Select all")
                                .tooltip("Select all (Ctrl+A)")
                                .on_click(cx.listener(|this, _, _, cx| this.select_all(cx))),
                        )
                    })
                    .when(marked > 0, |filters| {
                        filters
                            .child(
                                Button::new("all")
                                    .ghost()
                                    .small()
                                    .selected(self.shown == Shown::All)
                                    .label("All")
                                    .on_click(cx.listener(|this, _, _, cx| this.show(Shown::All, cx))),
                            )
                            .child(
                                Button::new("marked")
                                    .ghost()
                                    .small()
                                    .selected(self.shown == Shown::ToCheck)
                                    .icon(icon("triangle-alert"))
                                    .label(format!("{marked} to check"))
                                    .on_click(cx.listener(|this, _, _, cx| this.show(Shown::ToCheck, cx))),
                            )
                    })
            })
    }

    /// What can be done with the chosen prints.
    pub(super) fn actions(&self, wide: bool, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .items_center()
            .gap_1()
            .when(self.open.is_none(), |bar| {
                bar.child(div().text_sm().mr_2().child(format!("{} selected", self.selected.len()))).when(
                    self.selected.len() < self.items.len(),
                    |bar| {
                        bar.child(
                            Button::new("select-the-rest")
                                .ghost()
                                .small()
                                .label("Select all")
                                .tooltip("Select all (Ctrl+A)")
                                .on_click(cx.listener(|this, _, _, cx| this.select_all(cx))),
                        )
                    },
                )
            })
            .child(
                Button::new("turn-left")
                    .ghost()
                    .small()
                    .icon(icon("rotate-ccw"))
                    .tooltip("Rotate left (Shift+R)")
                    .on_click(cx.listener(|this, _, _, cx| this.turn(3, cx))),
            )
            .child(
                Button::new("turn-right")
                    .ghost()
                    .small()
                    .icon(icon("rotate-cw"))
                    .tooltip("Rotate right (R)")
                    .on_click(cx.listener(|this, _, _, cx| this.turn(1, cx))),
            )
            .when(self.open.is_none(), |bar| {
                bar.child(
                    Button::new("details")
                        .ghost()
                        .small()
                        .selected(self.form.shown)
                        .icon(icon("pencil-line"))
                        .when(wide, |button| button.label("Details"))
                        .tooltip("When, where and who (I)")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.form.shown = !this.form.shown;
                            cx.notify();
                        })),
                )
            })
            .child(self.copies_button(wide, cx))
            .child(self.move_menu(wide, cx))
            .child(
                Button::new("remove")
                    .ghost()
                    .small()
                    .icon(icon("trash"))
                    .when(wide, |button| button.label("Remove"))
                    .tooltip("Remove (Delete). You can undo it.")
                    .on_click(cx.listener(|this, _, _, cx| this.remove(cx))),
            )
    }

    pub(super) fn picture(&mut self, item: &Item, file: &Saved, turn: u8, size: u32, cx: &mut Context<Self>) -> Look {
        let path = item.batch.picture(file, self.removed());
        self.pictures.get(&path, turn, size, |this: &mut Self| &mut this.pictures, cx)
    }

    pub(super) fn grid(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = f32::from(window.viewport_size().width - SIDEBAR) - 2. * PAD;
        self.columns = ((width / SMALLEST_CELL) as usize).max(1);
        let cell = width / self.columns as f32;
        let rows = self.items.len().div_ceil(self.columns);
        uniform_list(
            "prints",
            rows,
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|row| {
                        let start = row * this.columns;
                        let end = (start + this.columns).min(this.items.len());
                        div().flex().px(px(PAD)).children(
                            (start..end).map(|place| this.card(place, cell, cx).into_any_element()).collect::<Vec<_>>(),
                        )
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.scroll)
        .size_full()
    }

    fn card(&mut self, place: usize, cell: f32, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let item = self.items[place].clone();
        let (id, selected) = (item.print.id.clone(), self.selected.contains(&item.print.id));
        let picture = self.picture(&item, &item.print.front, item.print.turn, THUMB, cx);
        let theme = cx.theme();
        let (muted, warning, empty) = (theme.muted_foreground, theme.warning, theme.muted);
        let (space, tall) = (cell - 22., (cell - 22.) * 0.74);
        let (wide, high) = match &picture {
            Look::Ready(picture) => {
                let scale = (space / picture.width).min(tall / picture.height);
                (picture.width * scale, picture.height * scale)
            }
            _ => (space, tall * 0.9),
        };
        let marked = !item.print.warnings.is_empty();
        let pencil = rgb(PENCIL);
        div()
            .id(SharedString::from(id.clone()))
            .group("card")
            .w(px(cell))
            .h(px(tall + CAPTION))
            .flex()
            .flex_col()
            .items_center()
            .cursor_pointer()
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| this.clicked(place, event, window, cx)))
            .child(
                div().h(px(tall + 8.)).w_full().flex().items_center().justify_center().child(
                    div()
                        .relative()
                        .p(px(3.))
                        .border_2()
                        .rounded(px(4.))
                        .border_color(if selected { pencil } else { gpui_kit::transparent_black().into() })
                        .child(match picture {
                            Look::Ready(picture) => img(picture.image)
                                .w(px(wide))
                                .h(px(high))
                                .object_fit(ObjectFit::Fill)
                                .into_any_element(),
                            waiting => div()
                                .w(px(wide))
                                .h(px(high))
                                .bg(empty)
                                .flex()
                                .items_center()
                                .justify_center()
                                .when(matches!(waiting, Look::Broken), |space| {
                                    space.child(icon("image-off").size_6().text_color(warning))
                                })
                                .into_any_element(),
                        })
                        .child(
                            div()
                                .id("tick")
                                .absolute()
                                .top(px(10.))
                                .left(px(10.))
                                .size(px(22.))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .border_1()
                                .border_color(gpui_kit::white())
                                .bg(if selected { pencil } else { gpui_kit::rgba(0x00000066) })
                                .when(!selected, |tick| tick.invisible().group_hover("card", |tick| tick.visible()))
                                .child(icon("check").size(px(14.)).text_color(gpui_kit::white()))
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    cx.stop_propagation();
                                    this.toggle(place, cx);
                                })),
                        ),
                ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .text_xs()
                    .text_color(muted)
                    .child(id.clone())
                    .when(marked, |caption| caption.child(icon("triangle-alert").size_3().text_color(warning)))
                    .when(!item.print.note.is_empty(), |caption| caption.child(icon("message-square-text").size_3()))
                    .when(self.fresh.contains(&id) && !marked, |caption| caption.child(icon("check").size_3())),
            )
    }

    fn copies_button(&self, wide: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        Button::new("copies")
            .ghost()
            .small()
            .icon(icon("images"))
            .when(wide, |button| button.label("Make copies"))
            .tooltip("Make copies to share")
            .disabled(self.job.is_some())
            .on_click(cx.listener(|this, _, window, cx| this.offer_copies(window, cx)))
    }

    fn move_menu(&self, wide: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let others: Vec<_> = self
            .batches
            .iter()
            .filter(|batch| self.place != Some(Place::Batch(batch.folder().into())))
            .map(|batch| (batch.folder().to_owned(), batch.log().name.clone()))
            .collect();
        Button::new("move")
            .ghost()
            .small()
            .icon(icon("folder-input"))
            .when(wide, |button| button.label("Move"))
            .tooltip("Move to another batch")
            .dropdown_menu(move |menu, _, _| {
                let new = this.clone();
                let menu = others.iter().fold(menu, |menu, (folder, name)| {
                    let (this, folder) = (this.clone(), folder.clone());
                    menu.item(PopupMenuItem::new(name.clone()).on_click(move |_, _, cx| {
                        this.update(cx, |this, cx| this.move_to(&folder, cx));
                    }))
                });
                let menu = if others.is_empty() { menu } else { menu.separator() };
                menu.item(PopupMenuItem::new("New batch…").on_click(move |_, window, cx| {
                    new.update(cx, |this, cx| this.start_naming(Naming::NewForChosen, window, cx));
                }))
            })
    }
}
