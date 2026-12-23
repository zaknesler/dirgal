use crate::ui::preview::PreviewWindow;
use crate::ui::viewer::ImageMenu;
use crate::ui::{
    gallery::view::{Direction, GalleryViewEvent, GroupHash, ScrollTarget, SelectionMode},
    model::*,
    *,
};
use crate::{
    core::{
        hash::hash_path,
        image::ImageId,
        util::{self},
    },
    ui::gallery::Gallery,
};
use gpui_kit::TaskExt as _;
use gpui_kit::component::WindowExt;
use gpui_kit::component::{
    input::{InputEvent, InputState},
    select::{SelectEvent, SelectState},
};
use gpui_kit::gpui::{Context, Entity, Window};
use std::path::{Path, PathBuf};

pub(super) fn file_noun(count: usize) -> &'static str {
    if count == 1 { "file" } else { "files" }
}

impl Gallery {
    /// React to a sort-field selection from the dropdown
    pub fn handle_sort(
        &mut self,
        _: &Entity<SelectState<Vec<String>>>,
        event: &SelectEvent<Vec<String>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let SelectEvent::Confirm(Some(label)) = event else {
            return;
        };
        let Some(&(key, _)) = SortKey::ALL.iter().find(|(_, l)| *l == label.as_str()) else {
            return;
        };
        let sort = Sort {
            key,
            ..self.settings.sort()
        };
        self.set_sort(sort, window, cx);
    }

    pub fn handle_refresh(
        &mut self,
        _: &actions::Refresh,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.refresh_library(cx);
    }

    pub fn handle_apply_preset(
        &mut self,
        actions::ApplyPreset(key): &actions::ApplyPreset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let config = self.state.read(cx).config.clone();

        // Slot 0 is the reset: bare config settings with no preset layered on
        let new = match key {
            0 => config.settings,
            _ => match config.presets.get(key) {
                Some(preset) => preset.with_defaults(config.settings),
                None => {
                    tracing::debug!(slot = key, "no preset bound to slot");
                    return;
                }
            },
        };

        self.apply_settings(new, window, cx);
    }

    /// Re-filter the gallery as the search input changes
    pub fn handle_input_event(
        &mut self,
        _: &Entity<InputState>,
        event: &InputEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change | InputEvent::PressEnter { .. } => {
                cx.stop_propagation();
                self.clear_selection(cx);
                self.reflow(cx);
            }
            _ => {}
        };
    }

    /// Handle an interaction emitted by a gallery view
    pub fn handle_view_event(&mut self, event: &GalleryViewEvent, cx: &mut Context<Self>) {
        match event {
            GalleryViewEvent::SelectImage { id, mode } => match mode {
                SelectionMode::Toggle if self.selected_images.contains(id) => {
                    self.remove_image_from_selection(id, cx);
                }
                SelectionMode::Toggle => {
                    self.add_image_to_selection(id, cx);
                }
                SelectionMode::Extend => {
                    self.add_images_until_selection(id, cx);
                }
                SelectionMode::Replace => self.select_single_image(id, cx),
            },
            GalleryViewEvent::OpenImage(id) => self.open_lightbox(id, cx),
            GalleryViewEvent::VisibleImagesChanged(ids) => {
                self.update_visible_thumbnails(ids, cx);
            }
        }
    }

    pub fn handle_up(&mut self, _: &actions::Up, _: &mut Window, cx: &mut Context<Self>) {
        if self.lightbox.is_some() {
            return;
        }

        self.select_adjacent_image(Direction::Up, cx);
    }

    pub fn handle_down(&mut self, _: &actions::Down, _: &mut Window, cx: &mut Context<Self>) {
        if self.lightbox.is_some() {
            return;
        }

        self.select_adjacent_image(Direction::Down, cx);
    }

    pub fn handle_left(&mut self, _: &actions::Left, _: &mut Window, cx: &mut Context<Self>) {
        if self.lightbox.is_some() {
            self.step(-1, cx);
            return;
        }

        self.select_adjacent_image(Direction::Left, cx);
    }

    pub fn handle_right(&mut self, _: &actions::Right, _: &mut Window, cx: &mut Context<Self>) {
        if self.lightbox.is_some() {
            self.step(1, cx);
            return;
        }

        self.select_adjacent_image(Direction::Right, cx);
    }

    pub fn handle_select_all(
        &mut self,
        _: &actions::SelectAll,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let images = self
            .current_view(cx)
            .selectable_images(&self.filtered_images);

        // TODO: combine selection logic somewhere?
        if images.len() == self.selected_images.len() {
            self.clear_selection(cx);
        } else {
            self.selected_images = images;
            cx.notify();
        }
    }

    /// Select everything but the first image in each group that has more than one image
    pub fn handle_select_all_but_first_in_groups(
        &mut self,
        _: &actions::SelectAllButFirstInGroups,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The grouped view is only rebuilt while shown, so catch it up first
        self.sync_grouped_view(cx);

        let selected = self
            .grouped_view
            .read(cx)
            .all_but_first_in_groups(&self.filtered_images);

        self.selected_images = selected;
        self.active_image = None;
        cx.notify();
    }

    pub fn handle_modify_selection(
        &mut self,
        action: &actions::ModifySelection,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dir = match action {
            actions::ModifySelection::Up => Direction::Up,
            actions::ModifySelection::Down => Direction::Down,
            actions::ModifySelection::Left => Direction::Left,
            actions::ModifySelection::Right => Direction::Right,
        };

        self.select_to_adjacent_image(dir, cx);
    }

    pub fn handle_open_lightbox(
        &mut self,
        _: &actions::OpenLightbox,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Open the lightbox if there is a single selected image, or if there are filtered images to show
        if self.lightbox.is_some() || self.filtered_images.is_empty() {
            return;
        }

        // Open currently-selected image
        if self.selected_images.len() == 1 {
            let id = self.selected_images[0].clone();
            self.open_lightbox(&id, cx);
            return;
        }

        let first = self.current_view(cx).first_image(&self.filtered_images);

        if let Some(id) = first {
            self.open_lightbox(&id, cx);
        }
    }

    pub fn handle_togle_view(
        &mut self,
        _: &actions::ToggleView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_view(window, cx);
    }

    pub fn handle_toggle_thumbnail_fit(
        &mut self,
        _: &actions::ToggleThumbnailFit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let thumbnail_fit = match self.settings.thumbnail_fit {
            ThumbnailFit::Cover => ThumbnailFit::Contain,
            ThumbnailFit::Contain => ThumbnailFit::Cover,
        };

        self.set_thumbnail_fit(thumbnail_fit, window, cx);
    }

    pub fn handle_close(
        &mut self,
        _: &actions::CloseLightbox,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_lightbox(cx);
    }

    pub fn handle_minimize(
        &mut self,
        _: &actions::Minimize,
        window: &mut Window,
        _: &mut Context<Self>,
    ) {
        window.minimize_window();
    }

    pub fn handle_zoom_in(&mut self, _: &actions::ZoomIn, _: &mut Window, cx: &mut Context<Self>) {
        // Zoom the open image rather than the grid behind it
        if self.lightbox.is_some() {
            self.zoom_lightbox_in(cx);
            return;
        }

        self.zoom_view_in(cx);
    }

    pub fn handle_zoom_out(
        &mut self,
        _: &actions::ZoomOut,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Zoom the open image rather than the grid behind it
        if self.lightbox.is_some() {
            self.zoom_lightbox_out(cx);
            return;
        }

        self.zoom_view_out(cx);
    }

    pub fn handle_zoom_reset(
        &mut self,
        _: &actions::ZoomReset,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.lightbox.is_some() {
            self.zoom_lightbox_reset(cx);
            return;
        }

        self.reset_view_zoom(cx);
    }

    pub fn handle_zoom_fill(
        &mut self,
        _: &actions::ZoomFill,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.zoom_lightbox_fill(cx);
    }

    pub fn handle_copy_path_to_clipboard(
        &mut self,
        action: &actions::CopyPathToClipboard,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            actions::CopyPathToClipboard::Current => {
                if let Some(id) = self.lightbox_image_id().cloned() {
                    self.copy_path_to_clipboard(id.path(), cx);
                } else if !self.selected_images.is_empty() {
                    self.copy_selected_paths_to_clipboard(cx);
                }
            }
            actions::CopyPathToClipboard::Path(path) => {
                self.copy_path_to_clipboard(path, cx);
            }
        }
    }

    pub fn handle_copy_image(
        &mut self,
        action: &actions::CopyImage,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = match action {
            actions::CopyImage::Current => self.current_image_paths().pop(),
            actions::CopyImage::Path(path) => Some(path.clone()),
        };

        if let Some(path) = path {
            self.copy_image_to_clipboard(path, cx);
        }
    }

    pub fn handle_trash_file(
        &mut self,
        action: &actions::TrashFile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let paths = match action {
            actions::TrashFile::Current => self.current_image_paths(),
            actions::TrashFile::Path(path) => vec![path.clone()],
        };
        if paths.is_empty() {
            return;
        }

        let count = paths.len();
        Self::confirm_then(
            format!("Move {count} {} to the trash?", file_noun(count)),
            "The files can be restored from the trash.",
            paths,
            Self::trash_files,
            window,
            cx,
        );
    }

    pub fn handle_delete_file(
        &mut self,
        action: &actions::DeleteFile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let paths = match action {
            actions::DeleteFile::Current => self.current_image_paths(),
            actions::DeleteFile::Path(path) => vec![path.clone()],
        };
        if paths.is_empty() {
            return;
        }

        let count = paths.len();
        Self::confirm_then(
            format!("Permanently delete {count} {}?", file_noun(count)),
            "Are you sure you want to permanently delete? This action cannot be undone.",
            paths,
            Self::delete_files,
            window,
            cx,
        );
    }

    /// Ask for confirmation, then run `action` on the paths
    fn confirm_then(
        title: String,
        description: &'static str,
        paths: Vec<PathBuf>,
        action: fn(&mut Self, &[PathBuf], &mut Context<Self>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let gallery = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let gallery = gallery.clone();
            let paths = paths.clone();
            alert
                .title(title.clone())
                .description(description)
                .show_cancel(true)
                .on_ok(move |_, _, cx| {
                    gallery
                        .update(cx, |gallery, cx| action(gallery, &paths, cx))
                        .ok();
                    true
                })
        });
    }

    pub fn handle_toggle_bookmark(
        &mut self,
        action: &actions::Bookmark,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let old_pos = self
            .lightbox_image_id()
            .and_then(|id| self.get_visible_position(id));

        match action {
            actions::Bookmark::Current => {
                if let Some(content_hash) = self
                    .lightbox_image_id()
                    .and_then(|id| self.get_image_entry(id))
                    .map(|entry| entry.content_hash)
                {
                    self.toggle_bookmark(&content_hash, cx);
                }
            }
            actions::Bookmark::Hash(hash) => {
                self.toggle_bookmark(hash, cx);
            }
        }

        // Go to next image on bookmarks page, or close the lightbox if there are no more images
        if self.page == Page::Bookmarks {
            if self.filtered_images.is_empty() {
                self.close_lightbox(cx);
            } else if let Some(current) = self.lightbox_image_id().cloned() {
                if self.get_visible_position(&current).is_some() {
                    self.step(1, cx);
                } else if let Some(pos) = old_pos {
                    // Current image was unbookmarked; the next one slid into its slot
                    let next = self.filtered_images[pos % self.filtered_images.len()].clone();
                    self.open_lightbox(&next, cx);
                }
            }
        }
    }

    /// Reveal an image's source file in the system file manager
    pub fn handle_open_in_finder(
        &mut self,
        action: &actions::OpenInFinder,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = match action {
            actions::OpenInFinder::Current => self.lightbox_image_id().map(ImageId::to_path_buf),
            actions::OpenInFinder::Path(p) => Some(p.clone()),
        };

        if let Some(p) = path
            && let Err(err) = util::reveal_in_file_manager(&p)
        {
            tracing::warn!(error = %err, "failed to open file manager");
            let message = format!("Couldn't open {}", util::file_manager_label());
            self.show_status(message, true, cx);
        }
    }

    /// Show an image in a window of its own
    pub fn handle_open_in_preview_window(
        &mut self,
        action: &actions::OpenInPreviewWindow,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = match action {
            actions::OpenInPreviewWindow::Current => self
                .lightbox_image_id()
                .or_else(|| self.selected_images.first())
                .cloned(),
            actions::OpenInPreviewWindow::Path(path) => Some(ImageId::new(path.clone())),
        };
        let Some(id) = id else {
            return;
        };

        let Some(entry) = self.get_image_entry(&id) else {
            return;
        };

        let dimensions = entry.dimensions;
        let menu = ImageMenu {
            content_hash: entry.content_hash,
            is_bookmarked: false,
            page: None,
        };
        let gallery = cx.entity();
        let thumb = self.peek_thumb_path(&id);
        let options = PreviewWindow::options(id.path(), dimensions, cx);
        let path = id.clone_path();

        gpui_kit::open_window(options, cx, move |window, cx| {
            PreviewWindow::view(gallery, path, thumb, dimensions, menu, window, cx)
        })
        .detach_and_log_err(cx);
    }

    /// Jump to an image on the gallery page, expanding its group and scrolling to its row
    pub fn handle_reveal_in_gallery(
        &mut self,
        actions::RevealInGallery(hash): &actions::RevealInGallery,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self.library.primary_for_content(hash) else {
            return;
        };
        let id = entry.id.clone();
        {
            let parent = entry
                .id
                .path()
                .parent()
                .unwrap_or(Path::new(""))
                .to_path_buf();
            self.grouped_view.update(cx, |view, _| {
                view.expand_group(GroupHash(hash_path(&parent)))
            });
        }

        self.page = Page::Gallery;
        self.close_lightbox(cx);
        self.select_single_image(&id, cx);
        self.reflow(cx);

        self.scroll_to_image(&id, cx);

        // The action may have come from a preview window
        let window = self.window;
        cx.defer(move |cx| {
            window
                .update(cx, |_, window, _| window.activate_window())
                .ok();
        });

        cx.notify();
    }

    pub fn handle_focus_search(
        &mut self,
        _: &actions::FocusSearch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.input_focus_handle.focus(window, cx);
    }

    pub fn handle_jump_to_top(
        &mut self,
        _: &actions::JumpToTop,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.scroll_view(ScrollTarget::Start, cx);
    }

    pub fn handle_jump_to_bottom(
        &mut self,
        _: &actions::JumpToBottom,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.scroll_view(ScrollTarget::End, cx);
    }

    /// Cycle to the previous page, wrapping around
    pub fn handle_prev_page(
        &mut self,
        _: &actions::PrevPage,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current_index = self.page.index();
        let total_pages = Page::ALL.len();
        let last_index = (current_index + total_pages - 1) % total_pages;

        self.set_page(Page::ALL[last_index].0, cx);
    }

    /// Cycle to the next page, wrapping around
    pub fn handle_next_page(
        &mut self,
        _: &actions::NextPage,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current_index = self.page.index();
        let total_pages = Page::ALL.len();
        let next_index = (current_index + 1) % total_pages;

        self.set_page(Page::ALL[next_index].0, cx);
    }

    /// Collapse every group, or expand all if everything is already collapsed
    pub fn handle_toggle_collapse(
        &mut self,
        _: &actions::CollapseAll,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.update_current_view(cx, |view| view.toggle_groups());
    }
}
