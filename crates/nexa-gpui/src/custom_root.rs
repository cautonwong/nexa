//! App-owned custom root view support for `HostLaunchConfig`.
//!
//! When an app supplies a custom root, the desktop host skips the shared
//! `LiveShellData` shell entirely and renders the app's own GPUI root view.

#![cfg(feature = "gpui-host")]

extern crate gpui_kit as gpui;

/// Builds an app-owned root view with the gpui-kit facade.
pub type CustomRootBuilder =
    std::rc::Rc<dyn Fn(&mut gpui_kit::Window, &mut gpui_kit::App) -> gpui_kit::AnyView>;

pub(crate) struct CustomRootHost {
    pub(crate) view: gpui_kit::AnyView,
}

impl gpui_kit::Render for CustomRootHost {
    fn render(
        &mut self,
        _window: &mut gpui_kit::Window,
        _cx: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        self.view.clone()
    }
}

/// A ready-to-render app-owned root view, independent of `LiveShellData`.
#[derive(Clone)]
pub struct CustomRootView {
    builder: CustomRootBuilder,
}

impl CustomRootView {
    pub fn new(builder: CustomRootBuilder) -> Self {
        Self { builder }
    }

    pub fn build(
        &self,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::App,
    ) -> gpui_kit::AnyView {
        (self.builder)(window, cx)
    }
}
