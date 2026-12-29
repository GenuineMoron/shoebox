//! The bar that says what the scanner is doing.

use super::*;

impl Shoebox {
    pub(super) fn dock(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted, border, background) = (theme.muted_foreground, theme.border, theme.title_bar);
        let line = div().flex().flex_1().min_w_0().items_center().gap_3().text_sm();
        let line = match (self.at_work(), &self.message) {
            (Some(work), _) => line.child(Spinner::new().color(rgb(PENCIL).into())).child(work),
            (None, Some(message)) => self.said(line, message, cx),
            (None, None) if self.batch().is_some() => line.text_color(muted).child(HOW_TO_LOAD),
            (None, None) => line,
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_6()
            .min_h(px(72.))
            .px(px(PAD))
            .py_3()
            .bg(background)
            .border_t_1()
            .border_color(border)
            .child(line)
            .children(self.stoppable().map(|stop| {
                Button::new("stop")
                    .outline()
                    .large()
                    .label("Stop")
                    .disabled(stop.is_wanted())
                    .on_click(cx.listener(|this, _, _, cx| this.stop(cx)))
            }))
            .when(self.progress.is_none() && self.batch().is_some(), |dock| {
                dock.child(
                    Button::new("scan")
                        .primary()
                        .large()
                        .icon(icon("scan-line"))
                        .label("Scan stack")
                        .disabled(self.cannot_scan())
                        .on_click(cx.listener(Self::scan)),
                )
            })
    }

    /// What is going on right now.
    fn at_work(&self) -> Option<String> {
        if self.stoppable().is_some_and(Stop::is_wanted) {
            return Some("Stopping…".into());
        }
        match (&self.progress, &self.job) {
            (Some(Progress { fed: 0, .. }), _) => Some("Waking the scanner…".into()),
            (Some(Progress { fed, saved, .. }), _) => {
                Some(format!("Scanning. {} through, {saved} saved to the drive.", count(*fed, "print")))
            }
            (None, Some(Job { doing, total: 0, .. })) => Some(format!("{doing}…")),
            (None, Some(Job { doing, done, total, .. })) => Some(format!("{doing}. {done} of {total} done.")),
            (None, None) => None,
        }
    }

    fn said(&self, line: Div, message: &Message, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme();
        let (picture, colour) = match message.trouble {
            true => ("triangle-alert", theme.warning),
            false => ("circle-check", theme.success),
        };
        line.child(icon(picture).size_4().flex_none().text_color(colour))
            .child(div().min_w_0().child(message.text.clone()))
            .when(message.undo, |line| {
                line.child(
                    Button::new("undo")
                        .outline()
                        .xsmall()
                        .label("Undo")
                        .on_click(cx.listener(|this, _, _, cx| this.undo(cx))),
                )
            })
            .when(message.show_marked && self.shown == Shown::All && self.batch().is_some(), |line| {
                line.child(
                    Button::new("show-marked")
                        .outline()
                        .xsmall()
                        .label("Show them")
                        .on_click(cx.listener(|this, _, _, cx| this.show(Shown::ToCheck, cx))),
                )
            })
            .child(Button::new("dismiss").ghost().xsmall().icon(icon("x")).tooltip("Dismiss").on_click(cx.listener(
                |this, _, _, cx| {
                    this.message = None;
                    cx.notify();
                },
            )))
    }

    /// What the Stop button stops: the stack, or else whatever runs in the background.
    fn stoppable(&self) -> Option<&Stop> {
        self.progress.as_ref().map(|progress| &progress.stop).or(self.job.as_ref().map(|job| &job.stop))
    }

    pub(super) fn stop(&mut self, cx: &mut Context<Self>) {
        if let Some(stop) = self.stoppable() {
            stop.stop();
            cx.notify();
        }
    }

    /// Whether there is anything to say or press.
    pub(super) fn has_dock(&self) -> bool {
        self.batch().is_some() || self.stoppable().is_some() || self.message.is_some()
    }
}
