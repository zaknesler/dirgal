// The zoom and scroll logic is ported from Zed's image_viewer crate (GPL-3.0-or-later):
// https://github.com/zed-industries/zed/blob/daec37bdc54d3985ff2a8175fd05b73d0444d569/crates/image_viewer/src/image_viewer.rs

use crate::core::image::ContentHash;
use crate::ui::{
    gallery::{constant::*, view::thumbnail::ImageTile},
    model::Page,
};
use gpui_kit::component::menu::ContextMenuExt;
use gpui_kit::gpui::{
    Bounds, ClickEvent, Context, DevicePixels, DispatchPhase, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ObjectFit, PinchEvent, Pixels, Point, ScrollEvent, Size, Window,
    canvas, div, img, point, prelude::*, px, size,
};
use std::path::Path;
use std::sync::Arc;

#[derive(Clone)]
pub struct ImageMenu {
    pub content_hash: ContentHash,
    pub is_bookmarked: bool,
    /// Page the image is shown on, or `None` in a preview window
    pub page: Option<Page>,
}

pub struct ImageViewer {
    /// Full-size image being shown
    path: Arc<Path>,
    /// Smaller image painted beneath the full one while it loads
    thumb: Option<Arc<Path>>,
    menu: Option<ImageMenu>,
    /// Pixel dimensions of the image, if they could be read
    dimensions: Option<(u32, u32)>,
    /// Bounds of the image area, measured while rendering
    area_bounds: Option<Bounds<Pixels>>,
    /// Multiple of the fitted size the image is drawn at
    zoom: f32,
    /// How far the image is scrolled from the center of the area
    offset: Point<Pixels>,
    /// The last position of the mouse, used to calculate dragging distance
    last_mouse_position: Option<Point<Pixels>>,
    /// Whether the mouse has moved since the last click, so a click after a drag doesn't close the lightbox
    /// For a single click this will remain false
    was_dragged: bool,
}

impl ImageViewer {
    pub fn new(path: Arc<Path>, dimensions: Option<(u32, u32)>) -> Self {
        Self {
            path,
            thumb: None,
            menu: None,
            dimensions,
            area_bounds: None,
            zoom: 1.0,
            offset: Point::default(),
            last_mouse_position: None,
            was_dragged: false,
        }
    }

    pub fn set_thumb(&mut self, thumb: Option<Arc<Path>>) {
        self.thumb = thumb;
    }

    pub fn set_menu(&mut self, menu: Option<ImageMenu>) {
        self.menu = menu;
    }

    /// Zoom in a step
    pub fn zoom_in(&mut self, cx: &mut Context<Self>) {
        self.zoom_by(ZOOM_STEP, None, cx);
    }

    /// Zoom out a step
    pub fn zoom_out(&mut self, cx: &mut Context<Self>) {
        self.zoom_by(1.0 / ZOOM_STEP, None, cx);
    }

    /// Drop the zoom and scroll offset, fitting the image to its area again
    pub fn zoom_reset(&mut self, cx: &mut Context<Self>) {
        self.zoom = 1.0;
        self.offset = Point::default();
        cx.notify();
    }

    /// Zoom until the shorter side of the image is flush with the area, then start at its top left
    pub fn zoom_fill(&mut self, cx: &mut Context<Self>) {
        let Some(zoom) = self.fill_zoom() else {
            return;
        };

        self.zoom = zoom.clamp(ZOOM_MIN, ZOOM_MAX);
        self.offset = self.scroll_slack();
        cx.notify();
    }

    /// Zoom by the given factor, optionally keeping the center position in place
    fn zoom_by(&mut self, factor: f32, center: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        let previous = self.zoom;
        self.zoom = (self.zoom * factor).clamp(ZOOM_MIN, ZOOM_MAX);

        // Shift the offset so the centered point stays put while the image grows around it
        if let Some((center, area)) = center.zip(self.area_bounds) {
            let ratio = self.zoom / previous;
            let from_image = center - area.center() - self.offset;

            self.offset += from_image.map(|distance| distance * (1.0 - ratio));
        }

        self.clamp_offset();
        cx.notify();
    }

    /// We keep track of the last mouse position to calculate dragging distance
    fn is_dragging(&self) -> bool {
        self.last_mouse_position.is_some()
    }

    /// Bounds of the image as drawn, which is smaller than the area when it is letterboxed
    fn image_bounds(&self) -> Option<Bounds<Pixels>> {
        let area = self.area_bounds?;
        let image_size = self.scaled_size()?;

        // Center the image in the area, then shift it by however far it is scrolled
        let origin = area.center() - image_size.center() + self.offset;

        Some(Bounds {
            origin,
            size: image_size,
        })
    }

    /// Bounds of the image relative to its area, where children are positioned from
    fn image_bounds_in_area(&self) -> Option<Bounds<Pixels>> {
        let bounds = self.image_bounds()?;

        Some(Bounds {
            origin: bounds.origin - self.area_bounds?.origin,
            size: bounds.size,
        })
    }

    /// Size of the image as drawn, fitted to the area and then scaled by the zoom level
    fn scaled_size(&self) -> Option<Size<Pixels>> {
        let (width, height) = self.dimensions?;

        // Compute the fitted size using the area (measured when it's rendered) and image dimensions
        let bounds = self.area_bounds?;
        let image_size = size(DevicePixels(width as i32), DevicePixels(height as i32));
        let fitted = ObjectFit::Contain.get_bounds(bounds, image_size).size;

        Some(size(fitted.width * self.zoom, fitted.height * self.zoom))
    }

    /// Zoom level at which the image covers the area rather than fitting inside it
    fn fill_zoom(&self) -> Option<f32> {
        let (width, height) = self.dimensions?;
        let area = self.area_bounds?.size;

        let scale_x = f32::from(area.width) / width as f32;
        let scale_y = f32::from(area.height) / height as f32;

        // The zoom is a multiple of the fitted size, so this is how much larger covering it is
        Some(f32::max(scale_x, scale_y) / f32::min(scale_x, scale_y))
    }

    /// How far the image can be scrolled from center before an edge comes inside the area
    fn scroll_slack(&self) -> Point<Pixels> {
        let (Some(area), Some(image_size)) = (self.area_bounds, self.scaled_size()) else {
            return Point::default();
        };

        // Find the hidden part of the image that cannot be scrolled into view
        let hidden = size(
            (image_size.width - area.size.width).max(px(0.)),
            (image_size.height - area.size.height).max(px(0.)),
        );

        hidden.center()
    }

    /// Only the hidden part of the image can be scrolled into view
    fn clamp_offset(&mut self) {
        let slack = self.scroll_slack();

        self.offset = point(
            self.offset.x.clamp(-slack.x, slack.x),
            self.offset.y.clamp(-slack.y, slack.y),
        );
    }

    /// Whether a position is within the bounds of the image itself
    fn is_position_within_image(&self, position: Point<Pixels>) -> bool {
        self.image_bounds()
            .is_none_or(|bounds| bounds.contains(&position))
    }

    /// Store the measured image area, re-rendering only when it changes
    fn set_area_bounds(&mut self, bounds: Bounds<Pixels>, cx: &mut Context<Self>) {
        if self.area_bounds == Some(bounds) {
            return;
        }

        self.area_bounds = Some(bounds);
        cx.notify();
    }

    /// Handle when the user begins dragging the image
    fn handle_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button == MouseButton::Left || event.button == MouseButton::Middle {
            self.last_mouse_position = Some(event.position);
            self.was_dragged = false;
            cx.notify();
        }
    }

    /// Handle when the user releases the mouse button, ending the image dragging
    fn handle_mouse_up(&mut self, _: &MouseUpEvent, _window: &mut Window, cx: &mut Context<Self>) {
        self.last_mouse_position = None;
        cx.notify();
    }

    /// Handle when the user moves the mouse, updating the offset if dragging
    fn handle_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_dragging() {
            return;
        }

        // Move the offset by the amount the user dragged since the last position
        if let Some(last_pos) = self.last_mouse_position {
            self.offset += event.position - last_pos;
            self.was_dragged = true;
        }

        // This is the new origin position for subsequent drag calculation
        self.last_mouse_position = Some(event.position);
        cx.notify();
    }

    /// Pan around (or zoom) the image
    fn handle_scroll_wheel(
        &mut self,
        event: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let delta = event.delta.pixel_delta(window.line_height());

        // Zoom when ctrl/cmd is pressed
        if event.modifiers.secondary(cx) {
            let amount = f32::from(delta.y).abs() * ZOOM_PER_PIXEL;
            let factor = if delta.y > px(0.) {
                1.0 + amount
            } else {
                1.0 / (1.0 + amount)
            };

            self.zoom_by(factor, Some(event.position), cx);
            return;
        }

        // Scroll the image, and stop it from moving past its own edges
        self.offset += delta;
        self.clamp_offset();
        cx.notify();
    }

    /// Pinch to zoom around the center of the gesture
    fn handle_pinch(&mut self, event: &PinchEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.zoom_by(1.0 + event.delta, Some(event.position), cx);
    }
}

impl Render for ImageViewer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let weak_viewer = this.downgrade();

        let path = self.path.clone();
        let thumb = self.thumb.clone().filter(|thumb| *thumb != self.path);
        let menu = self.menu.clone();
        let src_path = self.path.to_path_buf();
        let image_bounds = self.image_bounds_in_area();
        let is_dragging = self.is_dragging();

        let image = div()
            .id("viewer-image-area")
            .relative()
            .map(|el| match image_bounds {
                // Place the image where the zoom and scroll offset put it
                Some(bounds) => el
                    .absolute()
                    .left(bounds.origin.x)
                    .top(bounds.origin.y)
                    .w(bounds.size.width)
                    .h(bounds.size.height),
                // Fill the area until it has been measured
                None => el.size_full(),
            })
            .when_some(thumb, |el, thumb_path| {
                el.child(
                    img(thumb_path)
                        .id("viewer-thumb")
                        .absolute()
                        .size_full()
                        .object_fit(ObjectFit::Contain),
                )
            })
            .child(
                img(path)
                    .id("viewer-image")
                    .absolute()
                    .size_full()
                    .object_fit(ObjectFit::Contain),
            )
            .context_menu(move |popup, _, _| match &menu {
                Some(menu) => ImageTile::context_menu(
                    popup,
                    menu.content_hash,
                    menu.is_bookmarked,
                    menu.page,
                    &src_path,
                ),
                None => popup,
            });

        div()
            .id("image-area")
            .relative()
            .flex_1()
            .min_h_0()
            .size_full()
            .overflow_hidden()
            .on_click(cx.listener(|this, event: &ClickEvent, _, cx| {
                // Ignore the "click" that happens when it stop dragging
                if this.was_dragged {
                    cx.stop_propagation();
                    return;
                }

                // Do not close the lightbox when the click lands within the bounds of the image
                if this.is_position_within_image(event.position()) {
                    cx.stop_propagation();
                    return;
                }

                // Now the click will bubble up to the lightbox's click handler and should close the modal
            }))
            .on_scroll(cx.listener(Self::handle_scroll_wheel))
            .on_pinch(cx.listener(Self::handle_pinch))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::handle_mouse_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::handle_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::handle_mouse_up))
            .on_mouse_up(MouseButton::Middle, cx.listener(Self::handle_mouse_up))
            .on_mouse_move(cx.listener(Self::handle_mouse_move))
            .child(
                canvas(
                    move |bounds, _, cx| {
                        // We need to do this weird thing here to get the bounds
                        this.update(cx, |this, cx| this.set_area_bounds(bounds, cx))
                    },
                    move |_, _, window, _| {
                        // Listen for mouse up event on window, otherwise it won't work on trackpads
                        // https://github.com/zed-industries/zed/blob/daec37bdc54d3985ff2a8175fd05b73d0444d569/crates/image_viewer/src/image_viewer.rs#L502-L528
                        if is_dragging {
                            let weak_viewer = weak_viewer.clone();
                            window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                                if phase == DispatchPhase::Bubble
                                    && let Some(viewer) = weak_viewer.upgrade()
                                {
                                    viewer.update(cx, |this, cx| {
                                        this.last_mouse_position = None;
                                        cx.notify();
                                    });
                                }
                            });
                        }
                    },
                )
                .absolute()
                .size_full(),
            )
            .child(image)
    }
}
