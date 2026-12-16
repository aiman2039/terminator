//! Devices tool: polls only while shown, lists devices with hints, and
//! sends input only on an explicit request. No real device is used.
use super::*;
use crate::app::tests::support::painted_strings;
use terminator_core::devices::{Key, Platform};

fn draw(app: &mut App, ctx: &egui::Context) -> Vec<String> {
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(320.0, 700.0),
            )),
            ..Default::default()
        },
        |ui| app.devices_panel(ui),
    );
    output.textures_delta.clear();
    painted_strings(&output.shapes)
}

fn pixel() -> Device {
    Device {
        platform: Platform::Android,
        id: "emulator-5554".into(),
        name: "Pixel 8".into(),
        state: "device".into(),
    }
}

fn listed(app: &mut App, ctx: &egui::Context, agent: Option<AgentUse>) {
    let listing = Listing {
        devices: vec![pixel()],
        hints: vec!["iOS: xcrun not found.".into()],
    };
    app.handle_devices(ctx, DevicesUpdate::Listed(listing, agent));
}

#[test]
fn devices_are_polled_only_while_the_tool_shows() {
    let (mut app, ctx, _dir) = crate::app::fixture();
    assert!(
        draw(&mut app, &ctx)
            .iter()
            .any(|s| s.contains("Looking for"))
    );
    app.sync_devices_request();
    let request = app.devices.request.clone().unwrap();
    assert_eq!(request.selected, None);
    // Selecting a ready device asks for its screenshots.
    listed(&mut app, &ctx, None);
    app.devices.selected = Some("emulator-5554".into());
    draw(&mut app, &ctx);
    app.sync_devices_request();
    assert_eq!(
        app.devices
            .request
            .as_ref()
            .and_then(|r| r.selected.clone()),
        Some(pixel())
    );
    // A frame without the tool stops the polling.
    app.sync_devices_request();
    assert!(app.devices.request.is_none());
}

#[test]
fn listed_devices_show_hints_and_the_agent_chip() {
    let (mut app, ctx, _dir) = crate::app::fixture();
    let agent = AgentUse {
        device: "emulator-5554".into(),
        tool: "device_tap".into(),
        at: terminator_core::now(),
    };
    listed(&mut app, &ctx, Some(agent));
    let painted = draw(&mut app, &ctx).join("\n");
    assert!(painted.contains("Pixel 8"), "{painted}");
    assert!(painted.contains("xcrun not found"), "{painted}");
    assert!(painted.contains("agent controlled"), "{painted}");
    listed(&mut app, &ctx, None);
    assert!(!draw(&mut app, &ctx).join("\n").contains("agent controlled"));
}

#[test]
fn stale_screenshots_are_dropped_and_input_needs_a_selection() {
    let (mut app, ctx, _dir) = crate::app::fixture();
    listed(&mut app, &ctx, None);
    // Nothing selected: an input request is not sent.
    app.devices.send(Input::Key(Key::Home));
    app.devices.selected = Some("emulator-5554".into());
    draw(&mut app, &ctx);
    app.sync_devices_request();
    let image = egui::ColorImage::filled([4, 8], egui::Color32::BLACK);
    let stale = app.devices.generation.wrapping_sub(1);
    let device = "emulator-5554".to_owned();
    app.handle_devices(
        &ctx,
        DevicesUpdate::Shot(stale, device.clone(), Ok(image.clone())),
    );
    assert!(app.devices.shot.is_none());
    let current = app.devices.generation;
    app.handle_devices(&ctx, DevicesUpdate::Shot(current, device, Ok(image)));
    assert_eq!(
        app.devices.shot.as_ref().map(|shot| shot.size),
        Some((4, 8))
    );
    app.handle_devices(
        &ctx,
        DevicesUpdate::Sent("Pixel 8".into(), Err("boom".into())),
    );
    assert_eq!(
        app.devices.sent.as_deref(),
        Some("Could not send to Pixel 8: boom")
    );
}

#[test]
fn agent_device_control_is_off_by_default_and_saved_under_the_shared_key() {
    let prefs = crate::preferences::UiPreferences::default();
    assert!(!prefs.agent_device_control);
    let dir = tempfile::tempdir().unwrap();
    let mut prefs = prefs;
    prefs.agent_device_control = true;
    prefs.save(dir.path()).unwrap();
    assert!(terminator_core::devices::agents_allowed(dir.path()));
}
