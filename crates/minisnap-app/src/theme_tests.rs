use super::*;
use egui::{Context, RawInput, Theme};
use minisnap_core::config::ThemeSetting;

fn run_with_system_theme(ctx: &Context, system_theme: Theme) {
    let input = RawInput {
        system_theme: Some(system_theme),
        ..Default::default()
    };
    let _ = ctx.run(input, |_ctx| {});
}

#[test]
fn test_apply_pinned_theme_ignores_the_system_theme() {
    let ctx = Context::default();
    apply(&ctx, ThemeSetting::Dark);
    run_with_system_theme(&ctx, Theme::Light);
    assert_eq!(
        ctx.theme(),
        Theme::Dark,
        "a pinned dark theme must not follow the system light theme"
    );

    let ctx = Context::default();
    apply(&ctx, ThemeSetting::Light);
    run_with_system_theme(&ctx, Theme::Dark);
    assert_eq!(
        ctx.theme(),
        Theme::Light,
        "a pinned light theme must not follow the system dark theme"
    );
}

#[test]
fn test_apply_system_theme_follows_system_changes() {
    let ctx = Context::default();
    apply(&ctx, ThemeSetting::System);

    run_with_system_theme(&ctx, Theme::Dark);
    assert_eq!(
        ctx.theme(),
        Theme::Dark,
        "the system theme must be used while the setting follows the system"
    );

    run_with_system_theme(&ctx, Theme::Light);
    assert_eq!(
        ctx.theme(),
        Theme::Light,
        "a later system change must reach the context"
    );
}

#[test]
fn test_tokens_match_the_active_visuals() {
    for (setting, system_theme) in [
        (ThemeSetting::Light, Theme::Light),
        (ThemeSetting::Dark, Theme::Dark),
    ] {
        let ctx = Context::default();
        apply(&ctx, setting);
        run_with_system_theme(&ctx, system_theme);

        let active = tokens(&ctx);
        assert_eq!(
            active.theme,
            ctx.theme(),
            "the token set must name the active theme"
        );
        assert_eq!(
            ctx.style().visuals.panel_fill,
            active.bg,
            "the panel fill must come from the active token set"
        );
    }
}

#[test]
fn test_inline_selection_fill_is_a_translucent_accent() {
    for set in [Tokens::light(), Tokens::dark()] {
        let fill = inline_selection_fill(&set);
        let [red, green, blue, alpha] = fill.to_srgba_unmultiplied();
        let accent = set.accent.to_srgba_unmultiplied();
        for (channel, accent_channel) in [red, green, blue].into_iter().zip(accent) {
            assert!(
                channel.abs_diff(accent_channel) <= 1,
                "the selection fill must use the accent colour: {fill:?}"
            );
        }
        assert!(
            (1..=254).contains(&alpha),
            "the selection fill must stay translucent: {fill:?}"
        );
    }
}

#[test]
fn test_mix_blends_between_base_and_overlay() {
    let base = Color32::from_rgb(10, 20, 30);
    let overlay = Color32::from_rgb(200, 100, 250);

    assert_eq!(mix(base, overlay, 0.0), base);
    assert_eq!(mix(base, overlay, 1.0), overlay);
    assert_eq!(mix(base, overlay, 0.5), Color32::from_rgb(105, 60, 140));
}
