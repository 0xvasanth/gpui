//! Windows for the headless platform client.
//!
//! A headless window has no compositor surface and no GPU: layout, text
//! shaping, and entity plumbing run normally, `draw` discards the scene, and
//! the sprite atlas hands out tiles without uploading pixels (the same
//! `HeadlessAtlas` GPUI's `TestWindow` uses). This lets command-line tools
//! drive real `Window`-based code paths without a display server.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    Bounds, Capslock, DispatchEventResult, DisplayId, ForegroundExecutor, GpuSpecs, HeadlessAtlas,
    Modifiers, Pixels, PlatformAtlas, PlatformDisplay, PlatformInput, PlatformInputHandler,
    PlatformWindow, Point, PromptButton, PromptLevel, RequestFrameOptions, Scene, Size,
    WindowAppearance, WindowBackgroundAppearance, WindowBounds, WindowControlArea, WindowParams,
    WindowVisibility,
};

struct HeadlessWindowState {
    bounds: Bounds<Pixels>,
    /// Held while this window exists, so the platform can tell that headless windows are open.
    _lease: Rc<()>,
    foreground_executor: ForegroundExecutor,
    input_handler: Option<PlatformInputHandler>,
    resize_callback: Option<Box<dyn FnMut(Size<Pixels>, f32)>>,
    moved_callback: Option<Box<dyn FnMut()>>,
    title: Option<String>,
    is_fullscreen: bool,
}

pub(crate) struct HeadlessWindow(Rc<RefCell<HeadlessWindowState>>);

impl raw_window_handle::HasWindowHandle for HeadlessWindow {
    fn window_handle(
        &self,
    ) -> Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
        // Headless windows are not backed by a native window.
        Err(raw_window_handle::HandleError::NotSupported)
    }
}

impl raw_window_handle::HasDisplayHandle for HeadlessWindow {
    fn display_handle(
        &self,
    ) -> Result<raw_window_handle::DisplayHandle<'_>, raw_window_handle::HandleError> {
        Err(raw_window_handle::HandleError::NotSupported)
    }
}

impl HeadlessWindow {
    pub(crate) fn new(
        params: WindowParams,
        lease: Rc<()>,
        foreground_executor: ForegroundExecutor,
    ) -> Self {
        Self(Rc::new(RefCell::new(HeadlessWindowState {
            bounds: params.window_bounds.get_bounds(),
            _lease: lease,
            foreground_executor,
            input_handler: None,
            resize_callback: None,
            moved_callback: None,
            title: None,
            is_fullscreen: false,
        })))
    }

    fn notify_geometry_change(&self, size_changed: bool, origin_changed: bool) {
        if !size_changed && !origin_changed {
            return;
        }
        let executor = self.0.borrow().foreground_executor.clone();
        let state = Rc::downgrade(&self.0);
        executor
            .spawn(async move {
                let Some(state) = state.upgrade() else {
                    return;
                };
                if size_changed {
                    let (size, callback) = {
                        let mut state = state.borrow_mut();
                        (state.bounds.size, state.resize_callback.take())
                    };
                    if let Some(mut callback) = callback {
                        callback(size, 1.0);
                        state.borrow_mut().resize_callback.get_or_insert(callback);
                    }
                } else if origin_changed {
                    let callback = state.borrow_mut().moved_callback.take();
                    if let Some(mut callback) = callback {
                        callback();
                        state.borrow_mut().moved_callback.get_or_insert(callback);
                    }
                }
            })
            .detach();
    }
}

impl PlatformWindow for HeadlessWindow {
    fn bounds(&self) -> Bounds<Pixels> {
        self.0.borrow().bounds
    }

    fn is_maximized(&self) -> bool {
        false
    }

    fn window_bounds(&self) -> WindowBounds {
        WindowBounds::Windowed(self.bounds())
    }

    fn content_size(&self) -> Size<Pixels> {
        self.bounds().size
    }

    fn resize(&mut self, size: Size<Pixels>) {
        let size_changed = {
            let mut state = self.0.borrow_mut();
            let changed = state.bounds.size != size;
            state.bounds.size = size;
            changed
        };
        self.notify_geometry_change(size_changed, false);
    }

    fn set_bounds(&mut self, bounds: Bounds<Pixels>, _display_id: Option<DisplayId>) {
        let (size_changed, origin_changed) = {
            let mut state = self.0.borrow_mut();
            if state.is_fullscreen {
                return;
            }
            let size_changed = state.bounds.size != bounds.size;
            let origin_changed = state.bounds.origin != bounds.origin;
            state.bounds = bounds;
            (size_changed, origin_changed)
        };
        self.notify_geometry_change(size_changed, origin_changed);
    }

    fn scale_factor(&self) -> f32 {
        1.0
    }

    fn appearance(&self) -> WindowAppearance {
        WindowAppearance::Dark
    }

    fn display(&self) -> Option<Rc<dyn PlatformDisplay>> {
        None
    }

    fn mouse_position(&self) -> Point<Pixels> {
        Point::default()
    }

    fn modifiers(&self) -> Modifiers {
        Modifiers::default()
    }

    fn capslock(&self) -> Capslock {
        Capslock::default()
    }

    fn set_input_handler(&mut self, input_handler: PlatformInputHandler) {
        self.0.borrow_mut().input_handler = Some(input_handler);
    }

    fn take_input_handler(&mut self) -> Option<PlatformInputHandler> {
        self.0.borrow_mut().input_handler.take()
    }

    fn prompt(
        &self,
        _level: PromptLevel,
        _msg: &str,
        _detail: Option<&str>,
        _answers: &[PromptButton],
    ) -> Option<futures::channel::oneshot::Receiver<usize>> {
        // Fall back to GPUI's rendered prompts.
        None
    }

    fn activate(&self) {}

    fn is_active(&self) -> bool {
        false
    }

    fn visibility(&self) -> WindowVisibility {
        // There is no display server: `draw` discards every scene.
        WindowVisibility::Hidden
    }

    fn is_hovered(&self) -> bool {
        false
    }

    fn background_appearance(&self) -> WindowBackgroundAppearance {
        WindowBackgroundAppearance::Opaque
    }

    fn set_title(&mut self, title: &str) {
        self.0.borrow_mut().title = Some(title.to_owned());
    }

    fn get_title(&self) -> String {
        self.0.borrow().title.clone().unwrap_or_default()
    }

    fn set_background_appearance(&self, _background: WindowBackgroundAppearance) {}

    fn minimize(&self) {}

    fn zoom(&self) {}

    fn toggle_fullscreen(&self) {
        let mut state = self.0.borrow_mut();
        state.is_fullscreen = !state.is_fullscreen;
    }

    fn is_fullscreen(&self) -> bool {
        self.0.borrow().is_fullscreen
    }

    // No compositor drives a frame loop, so frame and status callbacks are
    // dropped: anything that awaits a frame will never resolve headlessly.
    fn on_request_frame(&self, _callback: Box<dyn FnMut(RequestFrameOptions)>) {}

    fn on_input(&self, _callback: Box<dyn FnMut(PlatformInput) -> DispatchEventResult>) {}

    fn on_active_status_change(&self, _callback: Box<dyn FnMut(bool)>) {}

    fn on_visibility_change(&self, _callback: Box<dyn FnMut(WindowVisibility)>) {}

    fn on_hover_status_change(&self, _callback: Box<dyn FnMut(bool)>) {}

    fn on_resize(&self, callback: Box<dyn FnMut(Size<Pixels>, f32)>) {
        self.0.borrow_mut().resize_callback = Some(callback);
    }

    fn on_moved(&self, callback: Box<dyn FnMut()>) {
        self.0.borrow_mut().moved_callback = Some(callback);
    }

    fn on_display_changed(&self, _callback: Box<dyn FnMut()>) {}

    fn on_should_close(&self, _callback: Box<dyn FnMut() -> bool>) {}

    fn on_close(&self, _callback: Box<dyn FnOnce()>) {}

    fn on_hit_test_window_control(&self, _callback: Box<dyn FnMut() -> Option<WindowControlArea>>) {
    }

    fn on_appearance_changed(&self, _callback: Box<dyn FnMut()>) {}

    fn draw(&self, _scene: &Scene) {}

    fn sprite_atlas(&self) -> Arc<dyn PlatformAtlas> {
        Arc::new(HeadlessAtlas::default())
    }

    fn is_subpixel_rendering_supported(&self) -> bool {
        false
    }

    fn update_ime_position(&self, _bounds: Bounds<Pixels>) {}

    fn gpu_specs(&self) -> Option<GpuSpecs> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{TestDispatcher, WindowKind, point, px, size};
    use std::cell::Cell;

    fn test_window(dispatcher: &TestDispatcher) -> HeadlessWindow {
        let executor = ForegroundExecutor::new(Arc::new(dispatcher.clone()));
        let params = WindowParams {
            window_bounds: WindowBounds::Windowed(Bounds::new(
                point(px(0.), px(0.)),
                size(px(800.), px(600.)),
            )),
            titlebar: None,
            kind: WindowKind::Normal,
            is_movable: true,
            app_owns_titlebar_drag: false,
            is_resizable: true,
            is_minimizable: true,
            focus: false,
            show: false,
            icon: None,
            display_id: None,
            app_id: None,
            window_min_size: None,
        };
        HeadlessWindow::new(params, Rc::new(()), executor)
    }

    #[test]
    fn headless_set_bounds_defers_callbacks_skips_fullscreen_and_handles_drop() {
        let dispatcher = TestDispatcher::new(0);
        let mut window = test_window(&dispatcher);

        let resized = Rc::new(RefCell::new(Vec::new()));
        let moved = Rc::new(Cell::new(0usize));
        window.on_resize(Box::new({
            let resized = resized.clone();
            move |size, scale| resized.borrow_mut().push((size, scale))
        }));
        window.on_moved(Box::new({
            let moved = moved.clone();
            move || moved.set(moved.get() + 1)
        }));

        // Resize + move delivers resize once asynchronously.
        let target = Bounds::new(point(px(100.), px(50.)), size(px(1024.), px(768.)));
        window.set_bounds(target, None);
        assert_eq!(window.bounds(), target);
        assert!(resized.borrow().is_empty());
        dispatcher.run_until_parked();
        assert_eq!(resized.take(), vec![(target.size, 1.0)]);
        assert_eq!(moved.get(), 0);

        // Move-only delivers moved once asynchronously.
        let moved_bounds = Bounds::new(point(px(200.), px(120.)), target.size);
        window.set_bounds(moved_bounds, None);
        dispatcher.run_until_parked();
        assert!(resized.borrow().is_empty());
        assert_eq!(moved.get(), 1);

        // Fullscreen ignores set_bounds.
        window.toggle_fullscreen();
        window.set_bounds(
            Bounds::new(point(px(10.), px(10.)), size(px(300.), px(200.))),
            None,
        );
        dispatcher.run_until_parked();
        assert_eq!(window.bounds(), moved_bounds);
        assert!(resized.borrow().is_empty());
        assert_eq!(moved.get(), 1);

        // Dropping before the deferred callback runs is a no-op.
        window.toggle_fullscreen();
        window.set_bounds(
            Bounds::new(point(px(20.), px(30.)), size(px(640.), px(480.))),
            None,
        );
        drop(window);
        dispatcher.run_until_parked();
        assert!(resized.borrow().is_empty());
    }
}
