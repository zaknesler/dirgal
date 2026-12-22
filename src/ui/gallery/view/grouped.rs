use super::{Direction, GalleryView, GalleryViewEvent, ScrollTarget};
use crate::{
    assets::IconAsset,
    core::{
        hash::hash_path,
        image::{ContentHash, ImageId, compare_parents},
        path::group_segments,
        util,
    },
    ui::gallery::{
        Gallery,
        constant::{
            GRID_GAP, GRID_HEADER_HEIGHT, GRID_OUTER_MARGIN, GRID_TILE_MIN, MAX_COLS, MIN_COLS,
        },
        library::Library,
    },
};
use gpui_kit::component::{
    ActiveTheme, Sizable as _, VirtualListScrollHandle,
    breadcrumb::Breadcrumb,
    button::{Button, ButtonVariants as _},
    h_flex,
    scroll::{ScrollableElement, ScrollbarAxis},
    tag::Tag,
    v_virtual_list,
};
use gpui_kit::gpui::{
    AnyElement, Context, Entity, EventEmitter, Pixels, Render, ScrollStrategy, WeakEntity, Window,
    div, prelude::*, px,
};
use std::{
    cell::Cell,
    collections::HashSet,
    ops::Range,
    path::{Path, PathBuf},
    rc::Rc,
};

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
pub struct GroupHash(pub u64);

/// What images are grouped by
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum GroupMode {
    Directory,
    Duplicates,
}

#[derive(Clone, PartialEq)]
pub enum Row {
    Header(GroupHash),
    Tiles(Range<usize>),
}

impl Row {
    /// Split a range of images into tile rows
    fn chunk_tiles(offset: usize, len: usize, columns: usize) -> impl Iterator<Item = Row> {
        (0..len).step_by(columns).map(move |start| {
            let end = (start + columns).min(len);
            Row::Tiles(offset + start..offset + end)
        })
    }
}

pub struct Group {
    pub hash: GroupHash,
    pub path: PathBuf,
    pub range: Range<usize>,
}

pub struct GroupedView {
    gallery: WeakEntity<Gallery>,
    ordered_indices: Vec<usize>,
    rows: Vec<Row>,
    groups: Vec<Group>,
    mode: GroupMode,
    collapsed_groups: HashSet<GroupHash>,
    tile_size: f32,
    columns: usize,
    column_override: Option<usize>,
    /// Image last reached with up/down, and the column to stay in
    vertical_column: Cell<Option<(usize, usize)>>,

    scroll_handle: VirtualListScrollHandle,
    visible_rows: Range<usize>,
}

impl GroupedView {
    /// Create an empty grouped view
    pub fn new(gallery: WeakEntity<Gallery>, cx: &mut Context<Self>) -> Self {
        if let Some(parent) = gallery.upgrade() {
            cx.observe(&parent, |_, _, cx| cx.notify()).detach();
        }

        Self {
            gallery,
            ordered_indices: Vec::new(),
            rows: Vec::new(),
            groups: Vec::new(),
            mode: GroupMode::Directory,
            collapsed_groups: HashSet::new(),
            tile_size: GRID_TILE_MIN,
            columns: 1,
            column_override: None,
            vertical_column: Cell::new(None),
            scroll_handle: VirtualListScrollHandle::new(),
            visible_rows: 0..0,
        }
    }

    /// Calculate columns and tile size
    fn update_layout(&mut self, width: Pixels) {
        let available = width.as_f32() - GRID_OUTER_MARGIN * 2.0;
        let columns = self.column_override.unwrap_or_else(|| {
            (((available + GRID_GAP) / (GRID_TILE_MIN + GRID_GAP)).floor() as usize).max(1)
        });
        let tile_size =
            ((available - columns.saturating_sub(1) as f32 * GRID_GAP) / columns as f32).max(30.0);

        if columns != self.columns {
            self.columns = columns;
            self.rebuild_rows();
        }
        self.tile_size = tile_size;
    }

    /// Rebuild grouped ordering from the filtered images
    pub fn rebuild(&mut self, image_ids: &[ImageId], library: &Library, mode: GroupMode) {
        self.mode = mode;
        self.ordered_indices = (0..image_ids.len()).collect();

        // Duplicates are already grouped and sorted, so they keep their order
        match mode {
            GroupMode::Directory => self.ordered_indices.sort_by(|a, b| {
                match (library.get(&image_ids[*a]), library.get(&image_ids[*b])) {
                    (Some(a), Some(b)) => compare_parents(a, b),
                    _ => std::cmp::Ordering::Equal,
                }
            }),
            GroupMode::Duplicates => {}
        }

        self.rebuild_groups(image_ids, library);
        self.rebuild_rows();
    }

    /// Return a grouped row
    fn row(&self, index: usize) -> Option<Row> {
        self.rows.get(index).cloned()
    }

    /// Find a group by hash
    fn group(&self, hash: GroupHash) -> Option<&Group> {
        self.groups.iter().find(|group| group.hash == hash)
    }

    /// Return the number of groups
    pub fn group_count(&self) -> usize {
        self.groups.len()
    }

    /// Check whether a group is collapsed
    fn is_collapsed(&self, hash: GroupHash) -> bool {
        self.collapsed_groups.contains(&hash)
    }

    /// Return filtered image indices for a grouped range
    fn image_indices(&self, range: Range<usize>) -> &[usize] {
        &self.ordered_indices[range]
    }

    /// Find an image's position in grouped order
    fn image_position(&self, image_ids: &[ImageId], id: &ImageId) -> Option<usize> {
        self.ordered_indices
            .iter()
            .position(|index| &image_ids[*index] == id)
    }

    /// Return the first image in an expanded group
    fn first_image(&self, image_ids: &[ImageId]) -> Option<ImageId> {
        self.groups
            .iter()
            .find(|group| !self.collapsed_groups.contains(&group.hash))
            .and_then(|group| self.ordered_indices.get(group.range.start))
            .map(|index| image_ids[*index].clone())
    }

    /// Return every image but the first in each group with more than one image
    pub fn all_but_first_in_groups(&self, image_ids: &[ImageId]) -> Vec<ImageId> {
        self.groups
            .iter()
            .filter(|group| group.range.len() > 1)
            .flat_map(|group| self.ordered_indices[group.range.start + 1..group.range.end].iter())
            .map(|index| image_ids[*index].clone())
            .collect()
    }

    /// Expand one group
    pub fn expand_group(&mut self, hash: GroupHash) {
        if self.collapsed_groups.remove(&hash) {
            self.rebuild_rows();
        }
    }

    /// Toggle one group
    fn toggle_group(&mut self, hash: GroupHash) {
        if !self.collapsed_groups.remove(&hash) {
            self.collapsed_groups.insert(hash);
        }
        self.rebuild_rows();
    }

    /// Collapse or expand every group
    fn toggle_all(&mut self) {
        if self.collapsed_groups.len() == self.groups.len() {
            self.collapsed_groups.clear();
        } else {
            self.collapsed_groups = self.groups.iter().map(|group| group.hash).collect();
        }
        self.rebuild_rows();
    }

    /// Record the rows requested by the virtualized list
    fn set_visible_rows(&mut self, rows: Range<usize>) -> bool {
        if self.visible_rows == rows {
            return false;
        }

        self.visible_rows = rows;
        true
    }

    /// Return filtered image indices requested by the virtualized list
    fn visible_image_indices(&self) -> Vec<usize> {
        if self.rows.is_empty() {
            return Vec::new();
        }

        let start = self.visible_rows.start.min(self.rows.len());
        let end = self.visible_rows.end.min(self.rows.len());

        self.rows[start..end]
            .iter()
            .filter_map(|row| match row {
                Row::Header(_) => None,
                Row::Tiles(range) => Some(self.ordered_indices[range.clone()].to_vec()),
            })
            .flatten()
            .collect()
    }

    /// Rebuild directory or duplicate groups
    fn rebuild_groups(&mut self, image_ids: &[ImageId], library: &Library) {
        self.groups.clear();

        // Duplicates are matched by content, so track the previous hash since paths differ
        let mut previous_content: Option<ContentHash> = None;

        for (position, index) in self.ordered_indices.iter().copied().enumerate() {
            let id = &image_ids[index];
            let entry = library.get(id);

            match self.mode {
                GroupMode::Directory => {
                    let parent = entry
                        .and_then(|entry| entry.id.path().parent())
                        .unwrap_or(Path::new(""));

                    match self.groups.last_mut() {
                        Some(group) if group.path == parent => group.range.end = position + 1,
                        _ => self.groups.push(Group {
                            hash: GroupHash(hash_path(parent)),
                            path: parent.to_path_buf(),
                            range: position..position + 1,
                        }),
                    }
                }
                GroupMode::Duplicates => {
                    let Some(entry) = entry else { continue };

                    match self.groups.last_mut() {
                        Some(group) if previous_content == Some(entry.content_hash) => {
                            group.range.end = position + 1
                        }
                        _ => self.groups.push(Group {
                            hash: GroupHash(entry.content_hash.0),
                            path: entry.id.path().to_path_buf(),
                            range: position..position + 1,
                        }),
                    }
                    previous_content = Some(entry.content_hash);
                }
            }
        }
    }

    /// Rebuild visible headers and tile rows
    fn rebuild_rows(&mut self) {
        self.rows.clear();
        self.vertical_column.take();

        for group in &self.groups {
            self.rows.push(Row::Header(group.hash));
            if !self.collapsed_groups.contains(&group.hash) {
                self.rows.extend(Row::chunk_tiles(
                    group.range.start,
                    group.range.len(),
                    self.columns,
                ));
            }
        }
    }

    /// Return image indices from expanded groups
    fn visible_indices(&self) -> Vec<usize> {
        self.groups
            .iter()
            .filter(|group| !self.collapsed_groups.contains(&group.hash))
            .flat_map(|group| self.ordered_indices[group.range.clone()].iter().copied())
            .collect()
    }

    /// Return the image index in the same column of the row above or below
    fn vertical_neighbor(&self, index: usize, direction: Direction) -> Option<usize> {
        let position = self.ordered_indices.iter().position(|i| *i == index)?;
        let tiles = self
            .rows
            .iter()
            .filter_map(|row| match row {
                Row::Header(_) => None,
                Row::Tiles(range) => Some(range),
            })
            .collect::<Vec<_>>();

        let row = tiles.iter().position(|range| range.contains(&position))?;
        let column = match self.vertical_column.get() {
            Some((last, column)) if last == index => column,
            _ => position - tiles[row].start,
        };
        let next = match direction {
            Direction::Up => tiles[row.saturating_sub(1)],
            _ => tiles[(row + 1).min(tiles.len() - 1)],
        };

        let next = self.ordered_indices[(next.start + column).min(next.end - 1)];
        self.vertical_column.set(Some((next, column)));

        Some(next)
    }

    /// Render one grouped row
    fn render_row(&mut self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(row) = self.row(index) else {
            return div().into_any_element();
        };
        let Some(gallery) = self.gallery.upgrade() else {
            return div().into_any_element();
        };

        match row {
            Row::Header(group_hash) => self.render_header(&gallery, group_hash, cx),
            Row::Tiles(range) => self.render_tiles(&gallery, range, cx),
        }
    }

    /// Render a group header
    fn render_header(
        &self,
        gallery: &Entity<Gallery>,
        group_hash: GroupHash,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(group) = self.group(group_hash) else {
            return div().into_any_element();
        };
        let segments = group_segments(&gallery.read(cx).library.roots, &group.path);
        let count = group.range.len();
        let is_collapsed = self.is_collapsed(group_hash);

        h_flex()
            .id(("header", group_hash.0))
            .w_full()
            .items_center()
            .gap_2()
            .h(px(GRID_HEADER_HEIGHT))
            .px(px(GRID_OUTER_MARGIN))
            .cursor_pointer()
            .group("header")
            .on_click(cx.listener(move |view, _, _, cx| {
                view.toggle_group(group_hash);
                cx.notify();
            }))
            .child(
                Button::new(("chevron", group_hash.0))
                    .tooltip(if is_collapsed { "Expand" } else { "Collapse" })
                    .ghost()
                    .small()
                    .icon(if is_collapsed {
                        IconAsset::ChevronRight
                    } else {
                        IconAsset::ChevronDown
                    })
                    .text_color(cx.theme().muted_foreground)
                    .group_hover("header", |el| el.text_color(cx.theme().foreground))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        cx.stop_propagation();
                        view.toggle_group(group_hash);
                        cx.notify();
                    })),
            )
            .child(
                h_flex()
                    .items_center()
                    .flex_none()
                    .text_sm()
                    .font_weight(gpui_kit::gpui::FontWeight::SEMIBOLD)
                    .child(Breadcrumb::new().children(segments)),
            )
            .child(
                Tag::new()
                    .small()
                    .child(util::format_num(count).to_string()),
            )
            .into_any_element()
    }

    /// Render a row of image tiles
    fn render_tiles(
        &self,
        gallery: &Entity<Gallery>,
        range: Range<usize>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let gallery_state = gallery.read(cx);
        let image_ids = self
            .image_indices(range)
            .iter()
            .map(|index| gallery_state.filtered_images[*index].clone())
            .collect::<Vec<_>>();

        h_flex()
            .w_full()
            .gap(px(GRID_GAP))
            .py(px(GRID_GAP))
            .px(px(GRID_OUTER_MARGIN))
            .children(
                image_ids
                    .iter()
                    .map(|id| super::thumbnail::ImageTile::render(gallery, id, self.tile_size, cx)),
            )
            .into_any_element()
    }
}

impl Render for GroupedView {
    /// Render the virtualized grouped grid
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.update_layout(window.viewport_size().width);

        let gallery = self.gallery.upgrade().expect("gallery should exist");
        let visible = self.visible_image_indices();
        let image_ids = visible
            .into_iter()
            .filter_map(|index| gallery.read(cx).filtered_images.get(index).cloned())
            .collect::<Vec<_>>();
        cx.emit(GalleryViewEvent::VisibleImagesChanged(image_ids));

        let sizes = self
            .rows
            .iter()
            .map(|row| match row {
                Row::Header(_) => gpui_kit::gpui::Size::new(px(48.), px(48.)),
                Row::Tiles(_) => {
                    let size = self.tile_size + GRID_GAP;
                    gpui_kit::gpui::size(px(size), px(size))
                }
            })
            .collect::<Vec<_>>();

        div()
            .image_cache(crate::ui::cache::simple_lru_cache(
                crate::ui::CONTEXT_GRID,
                crate::ui::gallery::constant::GRID_CACHE_ITEMS,
            ))
            .flex_1()
            .min_h_0()
            .relative()
            .child(
                v_virtual_list(
                    cx.entity().clone(),
                    "grouped-list",
                    Rc::new(sizes),
                    |view, visible_range, _, cx| {
                        if view.set_visible_rows(visible_range.clone()) {
                            cx.notify();
                        }

                        let mut rows = Vec::new();

                        for index in visible_range {
                            rows.push(view.render_row(index, cx));
                        }

                        rows
                    },
                )
                .track_scroll(&self.scroll_handle)
                .size_full(),
            )
            .scrollbar(&self.scroll_handle, ScrollbarAxis::Vertical)
    }
}

impl EventEmitter<GalleryViewEvent> for GroupedView {}

impl GalleryView for GroupedView {
    /// Find the adjacent image in expanded groups
    fn neighbor(
        &self,
        image_ids: &[ImageId],
        current: Option<&ImageId>,
        direction: Direction,
    ) -> Option<ImageId> {
        let visible = self.visible_indices();
        if visible.is_empty() {
            return None;
        }

        let current = current
            .and_then(|id| visible.iter().position(|index| &image_ids[*index] == id))
            .unwrap_or(0);
        let delta = match direction {
            Direction::Left => -1,
            Direction::Right => 1,
            Direction::Up | Direction::Down => {
                let next = self.vertical_neighbor(visible[current], direction)?;
                return Some(image_ids[next].clone());
            }
        };
        let next = (current as isize + delta).clamp(0, visible.len() as isize - 1) as usize;

        visible.get(next).map(|index| image_ids[*index].clone())
    }

    /// Find the image `delta` places from `current` in grouped order, wrapping at the ends
    fn step(&self, image_ids: &[ImageId], current: &ImageId, delta: isize) -> Option<ImageId> {
        if self.ordered_indices.is_empty() {
            return None;
        }

        let pos = self.image_position(image_ids, current).unwrap_or(0) as isize;
        let next = (pos + delta).rem_euclid(self.ordered_indices.len() as isize) as usize;

        Some(image_ids[self.ordered_indices[next]].clone())
    }

    /// Index of an image in grouped order
    fn position(&self, image_ids: &[ImageId], id: &ImageId) -> Option<usize> {
        self.image_position(image_ids, id)
    }

    /// Return the images in expanded groups
    fn selectable_images(&self, image_ids: &[ImageId]) -> Vec<ImageId> {
        self.visible_indices()
            .into_iter()
            .map(|index| image_ids[index].clone())
            .collect()
    }

    /// Scroll the grouped list to a target
    fn scroll_to(&mut self, image_ids: &[ImageId], target: ScrollTarget) -> bool {
        if self.rows.is_empty() {
            return false;
        }

        let (row, strategy) = match target {
            ScrollTarget::Start => (0, ScrollStrategy::Top),
            ScrollTarget::End => (self.rows.len() - 1, ScrollStrategy::Bottom),
            ScrollTarget::Image(id) => {
                let Some(position) = self.image_position(image_ids, &id) else {
                    return false;
                };
                let Some(row) = self.rows.iter().position(|row| match row {
                    Row::Header(_) => false,
                    Row::Tiles(range) => range.contains(&position),
                }) else {
                    return false;
                };
                (row, ScrollStrategy::Nearest)
            }
        };

        self.scroll_handle.scroll_to_item(row, strategy);
        true
    }

    /// Return the first image in an expanded group
    fn first_image(&self, image_ids: &[ImageId]) -> Option<ImageId> {
        self.first_image(image_ids)
    }

    /// Enlarge grouped tiles
    fn zoom_in(&mut self) -> bool {
        let current = self.column_override.unwrap_or(self.columns);
        if current <= MIN_COLS {
            return false;
        }
        self.column_override = Some(current - 1);
        true
    }

    /// Shrink grouped tiles
    fn zoom_out(&mut self) -> bool {
        let current = self.column_override.unwrap_or(self.columns);
        if current >= MAX_COLS {
            return false;
        }
        self.column_override = Some(current + 1);
        true
    }

    /// Restore automatic grouped sizing
    fn zoom_reset(&mut self) -> bool {
        self.column_override.take().is_some()
    }

    /// Collapse or expand every group
    fn toggle_groups(&mut self) -> bool {
        if self.groups.is_empty() {
            return false;
        }
        self.toggle_all();
        true
    }
}
