use crate::ui::{gallery::Gallery, model::*, *};
use crate::{
    assets::IconAsset,
    core::{image::format_bytes, util},
};
use gpui_kit::component::{
    ActiveTheme, Icon, Selectable as _, Sizable as _,
    button::{Button, ButtonVariants as _, Toggle, ToggleGroup, ToggleVariants},
    h_flex,
    input::Input,
    select::Select,
    tab::{Tab, TabBar},
    tag::Tag,
    tooltip::Tooltip,
    v_flex,
};
use gpui_kit::gpui::{
    App, ClickEvent, Context, FocusHandle, Focusable, Window, div, prelude::*, px,
};
use std::collections::HashSet;

impl Gallery {
    /// Render the page navigation tabs
    fn render_tab_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let page_index = self.page.index();

        TabBar::new("navigation")
            .w_full()
            .selected_index(page_index)
            .px_2()
            .on_click(cx.listener(|this, selected_index, _, cx| {
                let (page, _, _) = Page::ALL[*selected_index];
                this.set_page(page, cx);
            }))
            .children(Page::ALL.iter().map(|(_, name, icon)| {
                Tab::new().px_2().min_h(px(48.)).child(
                    h_flex()
                        .gap_2()
                        .child(
                            div()
                                .text_color(cx.theme().muted_foreground)
                                .child(Icon::new(*icon)),
                        )
                        .child(*name),
                )
            }))
            .suffix(self.render_controls(cx))
    }

    /// Render the zoom, fit, and sort controls
    fn render_controls(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let sort_ascending = self.settings.sort().ascending;

        h_flex()
            .flex_none()
            .items_center()
            .gap_3()
            .pr_2()
            .child(
                h_flex()
                    .flex_none()
                    .items_center()
                    .child(
                        Button::new("grid-zoom-out")
                            .tooltip("Smaller thumbnails")
                            .rounded_r_none()
                            .bg(cx.theme().background)
                            .border_color(cx.theme().border)
                            .small()
                            .size_8()
                            .icon(IconAsset::Minus)
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.zoom_view_out(cx);
                            })),
                    )
                    .child(
                        Button::new("grid-zoom-in")
                            .tooltip("Larger thumbnails")
                            .rounded_l_none()
                            .border_l_0()
                            .bg(cx.theme().background)
                            .border_color(cx.theme().border)
                            .small()
                            .size_8()
                            .icon(IconAsset::Plus)
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.zoom_view_in(cx);
                            })),
                    ),
            )
            .child(
                ToggleGroup::new("thumbnail-fit-toggle")
                    .segmented()
                    .outline()
                    .children(ThumbnailFit::ALL.iter().map(|(fit, name, icon)| {
                        Toggle::new(*fit)
                            .tooltip(*name)
                            .icon(*icon)
                            .checked(self.settings.thumbnail_fit == *fit)
                            .when(self.settings.thumbnail_fit == *fit, |el| {
                                el.bg(cx.theme().switch)
                            })
                    }))
                    .on_click(cx.listener(|this, checked: &Vec<bool>, window, cx| {
                        cx.stop_propagation();

                        // Treat as radio button
                        let clicked = checked
                            .iter()
                            .enumerate()
                            .filter(|(_, checked)| **checked)
                            .map(|(index, _)| ThumbnailFit::ALL[index].0)
                            .find(|fit| *fit != this.settings.thumbnail_fit);

                        if let Some(fit) = clicked {
                            this.set_thumbnail_fit(fit, window, cx);
                        }
                    })),
            )
            .child(
                h_flex()
                    .flex_none()
                    .items_center()
                    .child(
                        div()
                            .id("sort-select")
                            .tooltip(|window, cx| Tooltip::new("Sort by").build(window, cx))
                            .w(px(175.))
                            .child(
                                Select::new(&self.sort_select)
                                    .rounded_r_none()
                                    .bg(cx.theme().background),
                            ),
                    )
                    .child(
                        Button::new("sort-direction")
                            .tooltip(if sort_ascending {
                                "Sorted ascending"
                            } else {
                                "Sorted descending"
                            })
                            .rounded_l_none()
                            .border_l_0()
                            .bg(cx.theme().background)
                            .small()
                            .size_8()
                            .icon(if sort_ascending {
                                IconAsset::SortAscending
                            } else {
                                IconAsset::SortDescending
                            })
                            .on_click(cx.listener(|this, _, window, cx| {
                                cx.stop_propagation();
                                this.toggle_sort_direction(window, cx);
                            })),
                    ),
            )
    }

    /// Render the search input, image counts, and view toggle
    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let size = format_bytes(self.filtered_bytes);
        let count_label = match self.page {
            Page::Gallery if self.settings.view == View::Grouped => format!(
                "{} images in {} folders, {size}",
                util::format_num(self.filtered_images.len()),
                util::format_num(self.grouped_view.read(cx).group_count())
            ),
            Page::Gallery => format!(
                "{} images, {size}",
                util::format_num(self.filtered_images.len())
            ),
            Page::Bookmarks => format!(
                "{} bookmarked images, {size}",
                util::format_num(self.filtered_images.len())
            ),
            Page::Duplicates => format!(
                "{} duplicate images, {size} extra",
                util::format_num(self.filtered_images.len())
            ),
        };

        h_flex()
            .gap_2()
            .px_4()
            .py_3()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                Input::new(&self.input)
                    .cleanable(true)
                    .flex_1()
                    .min_w_0()
                    .max_w(px(400.))
                    .when(self.page == Page::Duplicates, |input| {
                        input.suffix(
                            Button::new("match-duplicate-groups")
                                .ghost()
                                .xsmall()
                                .icon(IconAsset::Copy)
                                .tooltip("Show every related duplicate for a given search")
                                .selected(self.match_duplicate_groups)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.toggle_match_duplicate_groups(cx);
                                })),
                        )
                    }),
            )
            .child(
                Button::new("refresh")
                    .tooltip("Refresh")
                    .ghost()
                    .icon(IconAsset::Refresh)
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.refresh_library(cx);
                    })),
            )
            .child(
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(count_label),
            )
            .child(
                h_flex()
                    .flex_none()
                    .ml_auto()
                    .gap_3()
                    .children(self.render_status())
                    .child(
                        ToggleGroup::new("view-toggle")
                            .segmented()
                            .outline()
                            .children(View::ALL.iter().map(|(view, name, icon)| {
                                Toggle::new(*view)
                                    .tooltip(format!("{name} view"))
                                    .icon(*icon)
                                    .checked(self.settings.view == *view)
                                    .when(self.settings.view == *view, |el| {
                                        el.bg(cx.theme().switch)
                                    })
                            }))
                            .on_click(cx.listener(|this, checked: &Vec<bool>, window, cx| {
                                cx.stop_propagation();

                                // Treat as radio button
                                let clicked = checked
                                    .iter()
                                    .enumerate()
                                    .filter(|(_, checked)| **checked)
                                    .map(|(index, _)| View::ALL[index].0)
                                    .find(|view| *view != this.settings.view);

                                if let Some(view) = clicked {
                                    this.set_view(view, window, cx);
                                }
                            })),
                    ),
            )
    }

    /// Render the current status message
    pub(super) fn render_status(&self) -> Option<Tag> {
        let status = self.status.as_ref()?;
        let tag = if status.is_error {
            Tag::danger().outline()
        } else {
            Tag::secondary()
        };

        Some(tag.flex_none().child(status.message.clone()))
    }

    fn render_floating_actions(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let should_hide = self.selected_images.is_empty() || self.lightbox.is_some();
        let num_selected = self.selected_images.len();
        let selected_hashes = self.selected_content_hashes();
        let all_bookmarked = !selected_hashes.is_empty() && {
            let bookmarked: HashSet<_> = self.library.bookmarks.iter().collect();
            selected_hashes.iter().all(|hash| bookmarked.contains(hash))
        };
        let selection_label = format!(
            "{} {} selected",
            util::format_num(num_selected),
            if num_selected == 1 { "image" } else { "images" }
        );
        let selected_bytes = self
            .selected_images
            .iter()
            .filter_map(|id| self.get_image_entry(id))
            .map(|entry| entry.bytes)
            .sum();

        h_flex()
            .when(should_hide, |el| el.hidden())
            .p_4()
            .w_full()
            .absolute()
            .bottom_4()
            .justify_center()
            .child(
                h_flex()
                    .id("info-bar")
                    .occlude()
                    .shadow_2xl()
                    .min_w_0()
                    .max_w(px(420.))
                    .w_full()
                    .items_center()
                    .overflow_hidden()
                    .justify_between()
                    .gap_3()
                    .py_2()
                    .pl_4()
                    .pr_2()
                    .rounded_xl()
                    .bg(cx.theme().background.opacity(0.875))
                    .border_1()
                    .border_color(cx.theme().border)
                    .text_sm()
                    .text_color(cx.theme().foreground)
                    .cursor_default()
                    .on_click(cx.listener(|_, _, _, cx| cx.stop_propagation()))
                    .child(
                        h_flex()
                            .gap_2()
                            .whitespace_nowrap()
                            .child(selection_label)
                            .child(
                                div()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(format_bytes(selected_bytes)),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_none()
                            .gap_1()
                            .child(
                                Button::new("bulk-copy-path")
                                    .tooltip(if num_selected == 1 {
                                        "Copy path"
                                    } else {
                                        "Copy paths"
                                    })
                                    .ghost()
                                    .icon(IconAsset::Copy)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.copy_selected_paths_to_clipboard(cx);
                                    })),
                            )
                            .child(
                                Button::new("bulk-bookmark")
                                    .tooltip(if all_bookmarked {
                                        "Remove bookmark"
                                    } else {
                                        "Bookmark"
                                    })
                                    .ghost()
                                    .icon(if all_bookmarked {
                                        IconAsset::BookmarkOff
                                    } else {
                                        IconAsset::Bookmark
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.toggle_selected_bookmarks(cx);
                                    })),
                            )
                            .child(
                                Button::new("bulk-trash")
                                    .tooltip("Move to trash")
                                    .ghost()
                                    .icon(IconAsset::Trash)
                                    .on_click(cx.listener(
                                        |this, event: &ClickEvent, window, cx| {
                                            cx.stop_propagation();

                                            if event.modifiers().secondary(cx) {
                                                this.handle_delete_file(
                                                    &actions::DeleteFile::Current,
                                                    window,
                                                    cx,
                                                );
                                            } else {
                                                this.handle_trash_file(
                                                    &actions::TrashFile::Current,
                                                    window,
                                                    cx,
                                                );
                                            }
                                        },
                                    )),
                            ),
                    ),
            )
    }

    /// Render the placeholder shown when no images match
    fn render_empty(&self, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .flex_1()
            .items_center()
            .justify_center()
            .text_color(cx.theme().muted_foreground)
            .child("No images found.")
    }
}

impl Focusable for Gallery {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for Gallery {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .id(super::CONTEXT_GALLERY)
            .role(gpui_kit::gpui::Role::Group)
            .key_context(super::CONTEXT_GALLERY)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::handle_apply_preset))
            .on_action(cx.listener(Self::handle_up))
            .on_action(cx.listener(Self::handle_down))
            .on_action(cx.listener(Self::handle_left))
            .on_action(cx.listener(Self::handle_right))
            .on_action(cx.listener(Self::handle_select_all))
            .on_action(cx.listener(Self::handle_select_all_but_first_in_groups))
            .on_action(cx.listener(Self::handle_modify_selection))
            .on_action(cx.listener(Self::handle_open_lightbox))
            .on_action(cx.listener(Self::handle_togle_view))
            .on_action(cx.listener(Self::handle_toggle_thumbnail_fit))
            .on_action(cx.listener(Self::handle_close))
            .on_action(cx.listener(Self::handle_minimize))
            .on_action(cx.listener(Self::handle_zoom_in))
            .on_action(cx.listener(Self::handle_zoom_out))
            .on_action(cx.listener(Self::handle_zoom_reset))
            .on_action(cx.listener(Self::handle_zoom_fill))
            .on_action(cx.listener(Self::handle_toggle_bookmark))
            .on_action(cx.listener(Self::handle_copy_path_to_clipboard))
            .on_action(cx.listener(Self::handle_copy_image))
            .on_action(cx.listener(Self::handle_trash_file))
            .on_action(cx.listener(Self::handle_delete_file))
            .on_action(cx.listener(Self::handle_open_in_finder))
            .on_action(cx.listener(Self::handle_open_in_preview_window))
            .on_action(cx.listener(Self::handle_reveal_in_gallery))
            .on_action(cx.listener(Self::handle_focus_search))
            .on_action(cx.listener(Self::handle_jump_to_top))
            .on_action(cx.listener(Self::handle_jump_to_bottom))
            .on_action(cx.listener(Self::handle_prev_page))
            .on_action(cx.listener(Self::handle_next_page))
            .on_action(cx.listener(Self::handle_toggle_collapse))
            .on_action(cx.listener(Self::handle_refresh))
            .relative()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(self.render_tab_bar(cx))
            .child(self.render_header(cx))
            .map(|el| {
                if self.filtered_images.is_empty() {
                    el.child(self.render_empty(cx))
                } else {
                    match self.settings.view {
                        View::Grid => el.child(self.grid_view.clone()),
                        View::Grouped => el.child(self.grouped_view.clone()),
                        View::List => el.child(self.list_view.clone()),
                    }
                }
            })
            .when_some(
                self.lightbox.as_ref().and_then(|lightbox| {
                    let entry = self.get_image_entry(&lightbox.image_id)?;
                    Some((lightbox, entry))
                }),
                |el, (lightbox, entry)| el.child(self.render_lightbox(lightbox, entry, cx)),
            )
            .child(self.render_floating_actions(cx))
    }
}
