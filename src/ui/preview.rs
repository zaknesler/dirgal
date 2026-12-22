use crate::core::image::ContentHash;
use crate::ui::{
    CONTEXT_PREVIEW,
    actions::{self, ClosePreview},
    gallery::Gallery,
    state::SharedAppState,
    viewer::{ImageMenu, ImageViewer},
};
use gpui_kit::component::{ActiveTheme, v_flex};
use gpui_kit::gpui::{
    App, AppContext as _, Bounds, Context, Entity, FocusHandle, Focusable, TitlebarOptions,
    WeakEntity, Window, WindowBounds, WindowOptions, prelude::*, px, size,
};
use std::path::Path;
use std::sync::Arc;

const MIN_SIZE: f32 = 240.;
const MAX_WINDOW_PERCENT: f32 = 0.8;

pub struct PreviewWindow {
    gallery: WeakEntity<Gallery>,
    path: Arc<Path>,
    content_hash: ContentHash,
    viewer: Entity<ImageViewer>,
    focus_handle: FocusHandle,
}

impl PreviewWindow {
    pub fn view(
        gallery: Entity<Gallery>,
        path: Arc<Path>,
        thumb: Option<Arc<Path>>,
        dimensions: Option<(u32, u32)>,
        menu: ImageMenu,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        cx.new(|cx: &mut Context<Self>| {
            let focus_handle = cx.focus_handle();
            window.focus(&focus_handle, cx);

            // Close when the file is removed, either by the gallery or found missing by a refresh
            let state = SharedAppState::from_app(cx).entity().clone();
            cx.subscribe_in(&state, window, |this, _, _: &(), window, _| {
                if !this.path.exists() {
                    window.remove_window();
                }
            })
            .detach();

            // Close along with the main window
            cx.observe_release_in(&gallery, window, |_, _, window, _| window.remove_window())
                .detach();

            let content_hash = menu.content_hash;
            let viewer = cx.new(|_| {
                let mut viewer = ImageViewer::new(path.clone(), dimensions);
                viewer.set_thumb(thumb);
                viewer.set_menu(Some(menu));
                viewer
            });

            Self {
                gallery: gallery.downgrade(),
                path,
                content_hash,
                viewer,
                focus_handle,
            }
        })
    }

    /// Window options with a title from the file name, sized to fit the image on screen
    pub fn options(path: &Path, dimensions: Option<(u32, u32)>, cx: &App) -> WindowOptions {
        let title = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();

        let display = cx.primary_display().map(|display| display.bounds().size);
        let window_bounds = dimensions.zip(display).map(|((width, height), display)| {
            let (width, height) = (width as f32, height as f32);
            let scale = f32::min(
                1.0,
                f32::min(
                    f32::from(display.width) * MAX_WINDOW_PERCENT / width,
                    f32::from(display.height) * MAX_WINDOW_PERCENT / height,
                ),
            );
            let window_size = size(
                px((width * scale).max(MIN_SIZE)),
                px((height * scale).max(MIN_SIZE)),
            );

            WindowBounds::Windowed(Bounds::centered(None, window_size, cx))
        });

        WindowOptions {
            app_id: Some("dirgal".into()),
            window_bounds,
            window_min_size: Some(size(px(MIN_SIZE), px(MIN_SIZE))),
            titlebar: Some(TitlebarOptions {
                title: Some(title.into()),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    /// Run an action through the gallery's own handler
    fn forward<A>(
        &self,
        action: A,
        handler: fn(&mut Gallery, &A, &mut Window, &mut Context<Gallery>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.gallery
            .update(cx, |gallery, cx| handler(gallery, &action, window, cx))
            .ok();
    }

    fn handle_close(&mut self, _: &ClosePreview, window: &mut Window, _: &mut Context<Self>) {
        window.remove_window();
    }

    fn handle_zoom_in(&mut self, _: &actions::ZoomIn, _: &mut Window, cx: &mut Context<Self>) {
        self.viewer.update(cx, ImageViewer::zoom_in);
    }

    fn handle_zoom_out(&mut self, _: &actions::ZoomOut, _: &mut Window, cx: &mut Context<Self>) {
        self.viewer.update(cx, ImageViewer::zoom_out);
    }

    fn handle_zoom_reset(
        &mut self,
        _: &actions::ZoomReset,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.viewer.update(cx, ImageViewer::zoom_reset);
    }

    fn handle_zoom_fill(&mut self, _: &actions::ZoomFill, _: &mut Window, cx: &mut Context<Self>) {
        self.viewer.update(cx, ImageViewer::zoom_fill);
    }
}

impl Focusable for PreviewWindow {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for PreviewWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .id(CONTEXT_PREVIEW)
            .key_context(CONTEXT_PREVIEW)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::handle_close))
            .on_action(cx.listener(Self::handle_zoom_in))
            .on_action(cx.listener(Self::handle_zoom_out))
            .on_action(cx.listener(Self::handle_zoom_reset))
            .on_action(cx.listener(Self::handle_zoom_fill))
            .on_action(cx.listener(|this, _: &actions::CopyImage, window, cx| {
                let action = actions::CopyImage::Path(this.path.to_path_buf());
                this.forward(action, Gallery::handle_copy_image, window, cx);
            }))
            .on_action(
                cx.listener(|this, _: &actions::CopyPathToClipboard, window, cx| {
                    let action = actions::CopyPathToClipboard::Path(this.path.to_path_buf());
                    this.forward(action, Gallery::handle_copy_path_to_clipboard, window, cx);
                }),
            )
            .on_action(cx.listener(|this, _: &actions::OpenInFinder, window, cx| {
                let action = actions::OpenInFinder::Path(this.path.to_path_buf());
                this.forward(action, Gallery::handle_open_in_finder, window, cx);
            }))
            .on_action(
                cx.listener(|this, _: &actions::RevealInGallery, window, cx| {
                    let action = actions::RevealInGallery(this.content_hash);
                    this.forward(action, Gallery::handle_reveal_in_gallery, window, cx);
                }),
            )
            .size_full()
            .bg(cx.theme().background)
            .child(self.viewer.clone())
    }
}
