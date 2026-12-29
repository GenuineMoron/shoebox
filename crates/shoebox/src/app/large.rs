//! One print, large, front and back.

use super::*;

impl Shoebox {
    pub(super) fn viewer(&mut self, item: Item, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let place = self.items.iter().position(|other| other.print.id == item.print.id).unwrap_or(0);
        let area = window.viewport_size();
        let (wide, high) = (f32::from(area.width - SIDEBAR) - 2. * PAD, f32::from(area.height) - 380.);
        // A picture without a back is always shown alone.
        let showing = if item.print.back.is_some() { self.sides } else { Sides::Front };
        let both = showing == Sides::Both;
        let gap = 20.;
        // In a tall window the back goes under the front, so both stay big.
        let tall = high > wide;
        let mut sides = Vec::new();
        for (wanted, file, turn) in [
            (Sides::Front, Some(item.print.front.clone()), item.print.turn),
            (Sides::Back, item.print.back.clone(), item.print.back_turn),
        ] {
            let Some(file) = file.filter(|_| both || showing == wanted) else {
                continue;
            };
            let (space, high) = match (both, tall) {
                (true, true) => (wide, (high - gap) / 2.),
                (true, false) => ((wide - gap) / 2., high),
                _ => (wide, high),
            };
            let picture = self.picture(&item, &file, turn, LARGE, cx);
            sides.push(match picture {
                Look::Ready(picture) => {
                    let scale = (space / picture.width).min(high / picture.height);
                    img(picture.image)
                        .w(px(picture.width * scale))
                        .h(px(picture.height * scale))
                        .object_fit(ObjectFit::Fill)
                        .into_any_element()
                }
                waiting => div()
                    .w(px(space))
                    .h(px(high * 0.7))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(match waiting {
                        Look::Broken => div().child(format!("{} can't be opened.", file.file)).into_any_element(),
                        _ => Spinner::new().into_any_element(),
                    })
                    .into_any_element(),
            });
        }
        // A removed print can be looked at and put back, and nothing else.
        let removed = self.removed();
        let details = (!removed).then(|| self.details(cx));
        let theme = cx.theme();
        let (muted, warning) = (theme.muted_foreground, theme.warning);
        let choose = |sides: Sides| {
            cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| {
                this.sides = sides;
                cx.notify();
            })
        };
        let (show_both, show_front, show_back) = (choose(Sides::Both), choose(Sides::Front), choose(Sides::Back));
        let print = item.print;
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .h(px(56.))
                    .px(px(PAD - 8.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                Button::new("back-to-grid")
                                    .ghost()
                                    .small()
                                    .icon(icon("arrow-left"))
                                    .tooltip("Back to all prints (Esc)")
                                    .on_click(cx.listener(|this, _, window, cx| this.close_print(window, cx))),
                            )
                            .child(div().ml_1().font_weight(gpui_kit::FontWeight::SEMIBOLD).child(print.id.clone()))
                            .child(div().ml_2().text_sm().text_color(muted).child(format!(
                                "{} of {}",
                                place + 1,
                                self.items.len()
                            ))),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_1()
                            .child(Button::new("both").ghost().small().selected(both).label("Both").on_click(show_both))
                            .child(
                                Button::new("front")
                                    .ghost()
                                    .small()
                                    .selected(self.sides == Sides::Front)
                                    .label("Front")
                                    .tooltip("Flip with F")
                                    .on_click(show_front),
                            )
                            .child(
                                Button::new("back")
                                    .ghost()
                                    .small()
                                    .selected(self.sides == Sides::Back)
                                    .label("Back")
                                    .tooltip("Flip with F")
                                    .on_click(show_back),
                            ),
                    )
                    .child(match removed {
                        true => div().child(
                            Button::new("put-back")
                                .outline()
                                .small()
                                .icon(icon("undo-2"))
                                .label("Put it back")
                                .on_click(cx.listener(|this, _, _, cx| this.restore(cx))),
                        ),
                        false => self.actions(area.width > WIDE, cx),
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .when(tall, |sides| sides.flex_col())
                    .items_center()
                    .justify_center()
                    .gap(px(gap))
                    .px(px(PAD))
                    .children(sides),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .px(px(PAD))
                    .py_4()
                    .when(!print.warnings.is_empty(), |below| {
                        below.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .text_sm()
                                .child(icon("triangle-alert").size_4().text_color(warning))
                                .child(format!("Check this one: {}.", print.warnings.join("; "))),
                        )
                    })
                    .children(details),
            )
    }
}
