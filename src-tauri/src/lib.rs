use batmail_core::signatures::{self, ComposeContext, ResolvedSignature, SignatureConfig};

/// Picks and renders the signature for the message being composed.
#[tauri::command]
fn resolve_signature(
    config: SignatureConfig,
    context: ComposeContext,
) -> Result<ResolvedSignature, String> {
    signatures::resolve(&config, &context).map_err(|e| e.to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![resolve_signature])
        .run(tauri::generate_context!())
        .expect("error while running BatMail");
}
