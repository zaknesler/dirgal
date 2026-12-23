use crate::assets::IconAsset;
use crate::core::{
    image::{ImageEntry, ImageId, format_bytes},
    path::label_for,
    util,
};
use crate::ui::actions;
use crate::ui::gallery::Gallery;
use crate::ui::viewer::{ImageMenu, ImageViewer};
use crate::ui::{gallery::constant::*, model::*};
use gpui_kit::component::{
    ActiveTheme, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    tag::Tag,
    v_flex,
};
use gpui_kit::gpui::{ClickEvent, Context, Entity, SharedString, div, prelude::*, px};

pub struct Lightbox {
    pub image_id: ImageId,
    pub viewer: Entity<ImageViewer>,
}

impl Gallery {
    /// Image the lightbox is showing, if open
    pub fn lightbox_image_id(&self) -> Option<&ImageId> {
        self.lightbox.as_ref().map(|lightbox| &lightbox.image_id)
    }

    /// Zoom the lightbox image in a step
    pub fn zoom_lightbox_in(&mut self, cx: &mut Context<Self>) {
        self.update_viewer(cx, ImageViewer::zoom_in);
    }

    /// Zoom the lightbox image out a step
    pub fn zoom_lightbox_out(&mut self, cx: &mut Context<Self>) {
        self.update_viewer(cx, ImageViewer::zoom_out);
    }

    /// Fit the lightbox image back to its area
    pub fn zoom_lightbox_reset(&mut self, cx: &mut Context<Self>) {
        self.update_viewer(cx, ImageViewer::zoom_reset);
    }

    /// Zoom the lightbox image until it fills its area, leaving the longer side to scroll
    pub fn zoom_lightbox_fill(&mut self, cx: &mut Context<Self>) {
        self.update_viewer(cx, ImageViewer::zoom_fill);
    }

    fn update_viewer(
        &mut self,
        cx: &mut Context<Self>,
        update: impl FnOnce(&mut ImageViewer, &mut Context<ImageViewer>),
    ) {
        if let Some(lightbox) = self.lightbox.as_ref() {
            lightbox.viewer.update(cx, update);
        }
    }

    /// Render the full-size image with nav arrows, the thumbnail will render beneath while it loads
    fn render_lightbox_content(
        &self,
        lightbox: &Lightbox,
        entry: &ImageEntry,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let thumb = match self.thumbs.get(&entry.content_hash) {
            Some(ThumbState::Ready(p)) if p.as_ref() != entry.id.path() => Some(p.clone()),
            _ => None,
        };

        let menu = ImageMenu {
            content_hash: entry.content_hash,
            is_bookmarked: self.get_bookmark_index(&entry.content_hash).is_some(),
            page: Some(self.page),
        };

        let viewer = lightbox.viewer.clone();
        viewer.update(cx, |viewer, _| {
            viewer.set_thumb(thumb);
            viewer.set_menu(Some(menu));
        });

        let prev_button = |cx: &mut Context<'_, Self>| {
            Button::new("prev-arrow")
                .tooltip("Previous image")
                .ghost()
                .large()
                .w(px(56.))
                .h(px(88.))
                .icon(IconAsset::ChevronLeft)
                .on_click(cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.step(-1, cx);
                }))
        };

        let next_button = |cx: &mut Context<'_, Self>| {
            Button::new("next-arrow")
                .tooltip("Next image")
                .ghost()
                .large()
                .w(px(56.))
                .h(px(88.))
                .icon(IconAsset::ChevronRight)
                .on_click(cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.step(1, cx);
                }))
        };

        h_flex()
            .flex_1()
            .size_full()
            .min_w_0()
            .pt_4()
            .px_4()
            .gap_4()
            .child(prev_button(cx))
            .child(viewer)
            .child(next_button(cx))
    }

    /// Render the fullscreen lightbox overlay with backdrop and info bar
    pub fn render_lightbox(
        &self,
        lightbox: &Lightbox,
        entry: &ImageEntry,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        v_flex()
            .image_cache(super::cache::simple_lru_cache(
                super::CONTEXT_LIGHTBOX,
                LIGHTBOX_CACHE_ITEMS,
            ))
            .key_context(super::CONTEXT_LIGHTBOX)
            .id(super::CONTEXT_LIGHTBOX)
            .absolute()
            .inset_0()
            .items_center()
            .justify_center()
            .bg(gpui_kit::gpui::rgba(COLOR_BACKDROP))
            .occlude()
            .on_click(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.close_lightbox(cx);
            }))
            .cursor_default()
            .child(self.render_lightbox_content(lightbox, entry, cx))
            .child(self.render_info_bar(entry, cx))
    }

    /// Render the lightbox footer with position, name, size, and bookmark toggle
    fn render_info_bar(&self, entry: &ImageEntry, cx: &mut Context<Self>) -> impl IntoElement {
        let position = self
            .get_display_position(&entry.id, cx)
            .map(|p| p + 1)
            .unwrap_or(0);
        let counter = format!(
            "{} / {}",
            util::format_num(position),
            util::format_num(self.filtered_images.len())
        );
        let counter = || {
            Tag::secondary()
                .flex_none()
                .min_w_24()
                .p_2()
                .justify_center()
                .child(counter)
        };

        let name = label_for(&self.library.roots, entry.id.path());
        let name = || {
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_sm()
                .text_overflow(gpui_kit::gpui::TextOverflow::TruncateMiddle(
                    SharedString::new_static(TRUNCATE_STR),
                ))
                .child(name)
        };

        let dimensions = entry.dimensions;
        let bytes = format_bytes(entry.bytes);
        let info = || {
            h_flex()
                .gap_2()
                .text_right()
                .text_color(cx.theme().muted_foreground)
                .map(|el| {
                    if let Some((width, height)) = dimensions {
                        el.child(format!("{}x{}", width, height)).child("·")
                    } else {
                        el
                    }
                })
                .child(bytes)
        };

        let is_bookmarked = self.get_bookmark_index(&entry.content_hash).is_some();
        let content_hash = entry.content_hash;
        let path = entry.id.to_path_buf();

        let actions = || {
            h_flex()
                .flex_none()
                .text_color(cx.theme().muted_foreground)
                .child(
                    Button::new("copy-path")
                        .tooltip("Copy path")
                        .ghost()
                        .icon(IconAsset::Copy)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.copy_path_to_clipboard(&path, cx);
                        })),
                )
                .child(
                    Button::new("bookmark")
                        .tooltip(if is_bookmarked {
                            "Remove bookmark"
                        } else {
                            "Bookmark"
                        })
                        .ghost()
                        .icon(if is_bookmarked {
                            IconAsset::BookmarkOff
                        } else {
                            IconAsset::Bookmark
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.toggle_bookmark(&content_hash, cx);
                        })),
                )
                .child(
                    Button::new("trash")
                        .tooltip("Move to trash")
                        .ghost()
                        .icon(IconAsset::Trash)
                        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                            cx.stop_propagation();

                            if event.modifiers().secondary(cx) {
                                this.handle_delete_file(&actions::DeleteFile::Current, window, cx);
                            } else {
                                this.handle_trash_file(&actions::TrashFile::Current, window, cx);
                            }
                        })),
                )
        };

        h_flex().p_4().w_full().justify_center().child(
            h_flex()
                .id("info-bar")
                .min_w_0()
                .max_w(px(1200.))
                .w_full()
                .items_center()
                .overflow_hidden()
                .justify_between()
                .gap_3()
                .p_1p5()
                .rounded_xl()
                .bg(cx.theme().background)
                .border_1()
                .border_color(cx.theme().border)
                .text_sm()
                .text_color(cx.theme().foreground)
                .cursor_default()
                .on_click(cx.listener(|_, _, _, cx| cx.stop_propagation()))
                .child(counter())
                .child(name())
                .children(self.render_status())
                .child(info())
                .child(actions()),
        )
    }
}
