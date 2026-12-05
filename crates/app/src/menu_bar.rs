//! The menu bar Windows and Linux draw in the window, from the menus
//! [`crate::menu::install`] puts up. It works as GPUI Kit's `AppMenuBar` does
//! (click a title to open its menu, slide across the titles while one is
//! open, Left and Right to the next one), except for the focus as a menu
//! closes: GPUI Kit's bar always puts it back where it was, even after the
//! picked command has moved it, which closes the name field New folder and
//! Rename have just opened. Here the menu's own close decides, and it leaves
//! focus that a command moved alone.

use gpui_kit::{
    base::{
        ElementExt as _,
        actions::{SelectLeft, SelectRight},
    },
    component::{
        GlobalState, Selectable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        menu::{PopupMenu, PopupMenuItem},
    },
    prelude::FluentBuilder as _,
    *,
};

/// The space between a title and its menu.
const GAP: Pixels = px(4.);
/// The least space a menu keeps from the window's edges.
const MARGIN: Pixels = px(8.);

/// Where commands from a menu opened now would run.
type Target = dyn Fn(&Window, &App) -> Option<FocusHandle>;

/// The menu bar's titles and the menu open under one of them.
pub struct MenuBar {
    menus: Vec<OwnedMenu>,
    /// The open menu: its title's index and the menu.
    open: Option<(usize, Entity<PopupMenu>)>,
    /// Where commands run: the target as the first menu opened.
    origin: Option<FocusHandle>,
    target: Box<Target>,
    /// Where the bar ends, as last drawn: a menu has the room from there down.
    bottom: Pixels,
    _closed: Option<Subscription>,
}

impl MenuBar {
    /// A bar with no menus until [`MenuBar::reload`], whose commands run
    /// where `target` says as the first menu opens.
    pub fn new(target: impl Fn(&Window, &App) -> Option<FocusHandle> + 'static) -> Self {
        Self {
            menus: Vec::new(),
            open: None,
            origin: None,
            target: Box::new(target),
            bottom: px(0.),
            _closed: None,
        }
    }

    /// Takes the menus [`crate::menu::install`] last put up, closing an open one.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.menus = GlobalState::global(cx).app_menus().to_vec();
        self.forget_open();
        cx.notify();
    }

    /// Opens menu `ix` in place of the open one, focused.
    fn open(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.open.is_none() {
            self.origin = (self.target)(window, cx);
        }
        let items = self.menus[ix].items.clone();
        let origin = self.origin.clone();
        // Kept to the window, a menu taller than the room under the bar would move up over its
        // own title; it scrolls instead.
        let room = window.viewport_size().height - self.bottom - GAP - MARGIN;
        let menu = PopupMenu::build(window, cx, move |mut menu, _, _| {
            menu = menu.max_h(room).scrollable(true);
            if let Some(origin) = origin {
                menu = menu.action_context(origin);
            }
            for item in items {
                menu = match item {
                    OwnedMenuItem::Action {
                        name,
                        action,
                        checked,
                        disabled,
                        ..
                    } => menu.item(
                        PopupMenuItem::new(name)
                            .when(action.partial_eq(&crate::pane::DeletePermanently), |item| {
                                item.danger()
                            })
                            .action(action)
                            .checked(checked)
                            .disabled(disabled),
                    ),
                    OwnedMenuItem::Separator => menu.separator(),
                    // spud's menus have neither.
                    OwnedMenuItem::Submenu(_) | OwnedMenuItem::SystemMenu(_) => menu,
                };
            }
            menu
        });
        menu.focus_handle(cx).focus(window, cx);
        // The menu puts the focus back itself as it closes, when nothing it ran moved it.
        self._closed = Some(cx.subscribe(&menu, |this, _, _: &DismissEvent, cx| {
            this.forget_open();
            cx.notify();
        }));
        self.open = Some((ix, menu));
        cx.notify();
    }

    fn forget_open(&mut self) {
        self.open = None;
        self.origin = None;
        self._closed = None;
    }

    /// Opens the menu `step` titles along from the open one, wrapping around.
    fn step(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((ix, _)) = self.open {
            let count = self.menus.len() as isize;
            self.open((ix as isize + step).rem_euclid(count) as usize, window, cx);
        }
    }
}

impl Render for MenuBar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let open = self.open.as_ref().map(|(ix, _)| *ix);
        h_flex()
            .id("app-menu-bar")
            .role(Role::MenuBar)
            .h_full()
            .on_prepaint({
                let bar = cx.entity().downgrade();
                move |bounds, _, cx| {
                    bar.update(cx, |bar, _| bar.bottom = bounds.bottom()).ok();
                }
            })
            .gap_x_1()
            .on_action(cx.listener(|this, _: &SelectLeft, window, cx| this.step(-1, window, cx)))
            .on_action(cx.listener(|this, _: &SelectRight, window, cx| this.step(1, window, cx)))
            .children(self.menus.iter().enumerate().map(|(ix, menu)| {
                let menu_open = (self.open.as_ref())
                    .filter(|(open, _)| *open == ix)
                    .map(|(_, menu)| menu.clone());
                div()
                    .id(ix)
                    .relative()
                    .child(
                        Button::new("menu")
                            .small()
                            .py_0p5()
                            .compact()
                            .ghost()
                            .label(menu.name.clone())
                            .open(menu_open.is_some())
                            .on_mouse_down(
                                MouseButton::Left,
                                window.listener_for(&cx.entity(), move |this, _, window, cx| {
                                    // Keeps the click from dragging the window or taking the focus.
                                    window.prevent_default();
                                    cx.stop_propagation();
                                    // A click on the open menu's title closes it: the menu
                                    // closes itself on a click outside it, focus included.
                                    if open == Some(ix) {
                                        this.forget_open();
                                        cx.notify();
                                    } else {
                                        this.open(ix, window, cx);
                                    }
                                }),
                            ),
                    )
                    .on_hover(cx.listener(move |this, hovered: &bool, window, cx| {
                        if *hovered && this.open.as_ref().is_some_and(|(open, _)| *open != ix) {
                            this.open(ix, window, cx);
                        }
                    }))
                    .when_some(menu_open, |this, menu| {
                        this.child(deferred(
                            anchored()
                                .anchor(Anchor::TopLeft)
                                .snap_to_window_with_margin(MARGIN)
                                .child(div().occlude().top(GAP).child(menu)),
                        ))
                    })
            }))
    }
}
