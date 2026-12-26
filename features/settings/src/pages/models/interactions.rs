//! Settings model interactions and row rendering.

use opencode_ui::model_paint::Event as PaintEvent;
use opencode_ui::palette::{Pal, kit};
use rune::{Cursor, Drag, El, Phase, PointerButton, Tx, row, text};
use rune_kit::Switch;
use opencode_kit::model::Model;

use crate::host::SettingsHost;
use super::NAME_REGULAR;
use super::Folds;
pub(super) fn toggle_provider_fold(s: &mut dyn SettingsHost, provider: &str, tx: &mut Tx) {
    tx.instant();
    Folds::toggle(s, provider);
}

pub(super) fn toggle_model_visibility(s: &mut dyn SettingsHost, key: &str, visible: bool, tx: &mut Tx) {
    if consume_paint_click(s) {
        return;
    }
    tx.instant();
    s.set_model_visibility(key, visible);
}

pub(super) fn consume_paint_click(s: &mut dyn SettingsHost) -> bool {
    let paint = &mut s.settings_pages_mut().models_paint;
    if !paint.suppresses_click() {
        return false;
    }
    let _ = paint.step(PaintEvent::ClickConsumed);
    true
}

pub(super) fn paint_model_drag(s: &mut dyn SettingsHost, key: &str, shown: bool, d: &Drag, tx: &mut Tx) {
    let effect = match d.phase {
        Phase::Down => {
            let mouse =
                tx.button() == PointerButton::Primary && !opencode_ui::style::touch_controls();
            if !mouse {
                let _ = s
                    .settings_pages_mut()
                    .models_paint
                    .step(PaintEvent::PointerIgnored);
                return tx.live_only();
            }
            s.settings_pages_mut()
                .models_paint
                .step(PaintEvent::RowPressed {
                    key,
                    visible: shown,
                })
        }
        Phase::Move => {
            if !s.settings_pages().models_paint.painting() {
                return tx.live_only();
            }
            let Some(hit) = s.settings_pages().models_paint.hit(d.window_point()) else {
                return tx.live_only();
            };
            s.settings_pages_mut()
                .models_paint
                .step(PaintEvent::RowEntered { key: &hit })
        }
        Phase::Up => {
            if !s.settings_pages().models_paint.painting() {
                return tx.live_only();
            }
            let ev = if d.cancelled() {
                PaintEvent::PointerCancelled
            } else {
                PaintEvent::PointerReleased
            };
            let _ = s.settings_pages_mut().models_paint.step(ev);
            return tx.live_only();
        }
    };
    if let Some(eff) = effect {
        let cur = s
            .models()
            .iter()
            .find(|m| m.key == eff.key)
            .map(|m| s.model_visible(m));
        if cur != Some(eff.visible) {
            tx.instant();
            s.set_model_visibility(&eff.key, eff.visible);
        } else {
            tx.live_only();
        }
    } else {
        tx.live_only();
    }
}

pub(super) fn set_provider_visibility(
    s: &mut dyn SettingsHost,
    provider: &str,
    visible: bool,
    free: bool,
    tx: &mut Tx,
) {
    tx.instant();
    let keys: Vec<String> = s
        .models()
        .iter()
        .filter(|m| m.provider == provider && m.speed.is_none() && m.free == free)
        .map(|m| m.key.clone())
        .collect();
    for key in keys {
        s.set_model_visibility(&key, visible);
    }
}



pub(super) fn model_row<H: SettingsHost + 'static>(s: &H, p: &Pal, m: &Model) -> El {
    let shown = s.model_visible(m);
    let key = m.key.clone();
    let press_key = key.clone();
    let layout_key = key.clone();
    let drag_key = key.clone();
    row()
        .key(format!("settings-model-{}", m.key))
        .w_full()
        .py(16.0)
        .gap(16.0)
        .center_y()
        .cursor(Cursor::Pointer)
        .on_layout_tx(move |s: &mut H, rect, tx: &mut Tx| {
            s.settings_pages()
                .models_paint
                .record_rect(&layout_key, rect);
            tx.live_only();
        })
        .on_drag(move |s: &mut H, d: &mut Drag, tx: &mut Tx| {
            paint_model_drag(s, &drag_key, shown, d, tx)
        })
        .on_press_tx(move |s: &mut H, tx: &mut Tx| {
            toggle_model_visibility(s, &press_key, !shown, tx)
        })
        .child(
            text(m.name.clone())
                .font(NAME_REGULAR)
                .color(p.text)
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate()
                .help_when_truncated(m.name.clone())
                .help_above(),
        )
        .child(
            Switch::new(shown)
                .web()
                .label(m.name.clone())
                .hide_label()
                .on_toggle_tx(move |s: &mut H, tx: &mut Tx| {
                    toggle_model_visibility(s, &key, !shown, tx)
                })
                .build(kit(p)),
        )
}
