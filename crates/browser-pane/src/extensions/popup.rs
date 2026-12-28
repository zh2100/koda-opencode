use super::*;

impl BrowserHost {
    /// Renders the open anchored extension popup's OSR surface (`[25..800]×[25..600]`) with
    /// pointer, wheel, and keyboard forwarding (Escape dismisses the popup).
    pub fn popup_surface_el<S: 'static>(
        &self,
        key: impl Into<String>,
        scale: f32,
        view_zoom: f32,
        access: fn(&mut S) -> &mut BrowserHost,
    ) -> Option<El> {
        let PopupState::Open { tab_id, surface, size, placement, .. } = &self.extensions.popup else {
            return None;
        };
        let tab_id = *tab_id;
        let z = view_zoom.max(0.01);
        let (w_pt, h_pt) = if let Some((pw, ph)) = self.extensions.pane_size {
            let content = ((pw - 16.0).max(POPUP_MIN_W as f32), (ph - 12.0).max(POPUP_MIN_H as f32));
            let rect = popup_bounds(*placement, *size, content);
            (rect.width.max(POPUP_MIN_W) as f32, rect.height.max(POPUP_MIN_H) as f32)
        } else {
            (size.0 as f32, size.1 as f32)
        };
        let node = el().key(key.into()).w(w_pt).h(h_pt).focusable(true).pointer_buttons([PointerButton::Middle]);
        Some(
            frame::draw(node, surface)
                .surface_anchor(Align::Start, Align::Start)
                .surface_unscaled(true)
                .on_layout_tx(move |s: &mut S, [_, _, w, h], tx| {
                    let host = access(s);
                    let width_pt = (w * z).max(POPUP_MIN_W as f32);
                    let height_pt = (h * z).max(POPUP_MIN_H as f32);
                    let sc = scale.max(1.0);
                    host.send(HostMsg::Resize { tab_id, width_pt, height_pt, scale: sc });
                    tx.live_only();
                })
                .on_pointer_move_local(move |s: &mut S, p: PointerEvent, tx| {
                    access(s).send(HostMsg::MouseMove {
                        tab_id,
                        x: p.x * z,
                        y: p.y * z,
                        mods: pack_mods(tx.mods()),
                        leave: false,
                    });
                    tx.live_only();
                })
                .on_hover_change(move |s: &mut S, inside: bool, tx| {
                    if !inside {
                        access(s).send(HostMsg::MouseMove { tab_id, x: -1.0, y: -1.0, mods: 0, leave: true });
                    }
                    tx.live_only();
                })
                .on_drag(move |s: &mut S, d: &mut Drag, tx| {
                    let mods = pack_mods(tx.mods());
                    let btn = PointerBtn::from(tx.button());
                    let host = access(s);
                    match d.phase {
                        Phase::Down => {
                            host.set_popup_focused(true);
                            host.send(HostMsg::MouseButton {
                                tab_id,
                                x: d.x * z,
                                y: d.y * z,
                                button: btn,
                                up: false,
                                clicks: d.clicks.clamp(1, 3),
                                mods,
                            });
                        }
                        Phase::Move => {
                            host.send(HostMsg::MouseMove { tab_id, x: d.x * z, y: d.y * z, mods, leave: false });
                            tx.live_only();
                        }
                        Phase::Up => {
                            host.send(HostMsg::MouseButton {
                                tab_id,
                                x: d.x * z,
                                y: d.y * z,
                                button: btn,
                                up: true,
                                clicks: d.clicks.clamp(1, 3),
                                mods,
                            });
                            tx.live_only();
                        }
                    }
                })
                .on_wheel(move |s: &mut S, w: WheelEvent, tx| {
                    access(s).send(HostMsg::Wheel {
                        tab_id,
                        x: w.x * z,
                        y: w.y * z,
                        dx: w.dx,
                        dy: w.dy,
                        mods: pack_mods(w.mods),
                    });
                    tx.live_only();
                    true
                })
                .on_key(move |s: &mut S, ev: &KeyEvent, tx| {
                    if ev.key == Key::Escape {
                        access(s).close_extension_popup();
                        return true;
                    }
                    match access(s).forward_key(tab_id, ev, true) {
                        crate::client::KeyForward::Ignored => false,
                        crate::client::KeyForward::Forwarded => {
                            tx.live_only();
                            true
                        }
                        crate::client::KeyForward::StateChanged => true,
                        crate::client::KeyForward::PasteHost => {
                            tx.read_clipboard(move |s: &mut S, content, _| {
                                access(s).paste_host_clipboard(tab_id, content.text());
                            });
                            tx.live_only();
                            true
                        }
                    }
                })
                .on_key_up(move |s: &mut S, ev: &KeyEvent, tx| {
                    if ev.key == Key::Escape {
                        tx.live_only();
                        return true;
                    }
                    match access(s).forward_key(tab_id, ev, false) {
                        crate::client::KeyForward::Ignored => false,
                        crate::client::KeyForward::Forwarded | crate::client::KeyForward::PasteHost => {
                            tx.live_only();
                            true
                        }
                        crate::client::KeyForward::StateChanged => true,
                    }
                }),
        )
    }
}
