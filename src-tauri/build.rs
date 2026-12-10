// Declaring the app's commands in an app manifest makes every command deny-by-default:
// the frontend can only call commands that a capability file explicitly allows.
const COMMANDS: &[&str] = &[
    "app_info",
    "list_organizations",
    "list_fiscal_periods",
    "get_dashboard",
    "load_demo_data",
    "list_audit_events",
    "list_import_batches",
    "get_settings",
    "update_setting",
    "verify_audit_checkpoint",
];

fn main() {
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(COMMANDS)),
    )
    .expect("failed to run tauri-build");
}
