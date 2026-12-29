use gpui_kit::component::TitleBar;
use gpui_kit::{AppContext as _, Bounds, WindowBounds, WindowOptions, px, size};
use shoebox::{app::Shoebox, theme};

fn main() {
    // What the scanner did ends up in the journal, for when something goes wrong.
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("error,ff680w=info")).init();
    gpui_kit::application().with_assets(gpui_kit::assets::AllAssets).run(|cx| {
        gpui_kit::init(cx);
        theme::apply(cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(1320.), px(880.)), cx))),
            window_min_size: Some(size(px(760.), px(520.))),
            titlebar: Some(gpui_kit::TitlebarOptions {
                title: Some("Shoebox".into()),
                ..TitleBar::title_bar_options()
            }),
            app_id: Some("io.github.GenuineMoron.Shoebox".into()),
            ..TitleBar::window_options()
        };
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let window = gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| Shoebox::new(shoebox::app::Setup::from_config(), window, cx))
        });
        cx.spawn(async move |cx| {
            if let Err(error) = window.await {
                eprintln!("Shoebox couldn't open its window. It needs a graphics driver with Vulkan. ({error})");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
        cx.activate(true);
    });
}
