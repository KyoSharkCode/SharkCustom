//! Calls to Claude: the calendar's AI bar and the drawer's note of the day. Each call runs
//! on its own short-lived thread with a small runtime, and only when the person uses it
//! (or, for the note, once a day when the drawer opens). Nothing stays running.

use anthropic::types::beta::messages::{
    BetaEffortLevel, BetaFallbacksParam, BetaJsonOutputFormat, BetaMessageParam,
    BetaOutputConfig, BetaStopReason, MessageCreateParams,
};
use anthropic::{ApiErrorKind, CallError, Client};
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

/// Opus 5.6 needs the account's standard 30-day data retention (the default).
const MODEL: &str = "claude-opus-5-6";
const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";

pub type Slot = Arc<Mutex<Option<Result<String, String>>>>;

fn friendly(e: &CallError) -> String {
    match e {
        CallError::Api(a) => match a.kind() {
            ApiErrorKind::Authentication | ApiErrorKind::PermissionDenied => {
                "Claude no aceptó la clave. Revísala en Ajustes.".into()
            }
            ApiErrorKind::RateLimit => "Claude está saturado ahora. Prueba en un rato.".into(),
            ApiErrorKind::PaymentRequired => "La cuenta de Claude no tiene saldo.".into(),
            _ => format!("Claude respondió con un error ({}).", a.status().as_u16()),
        },
        CallError::Timeout(_) => "Claude tardó demasiado. Prueba otra vez.".into(),
        CallError::Connection(_) => "Sin conexión con Claude. ¿Hay internet?".into(),
        _ => "No pude hablar con Claude.".into(),
    }
}

/// Runs one request on a worker thread and posts `msg` to `notify` with the answer in `slot`.
fn spawn(
    key: String,
    params: MessageCreateParams,
    slot: Slot,
    notify: HWND,
    msg: u32,
    what: &'static str,
) {
    let target = notify.0 as isize;
    std::thread::spawn(move || {
        let result = (|| -> Result<String, String> {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "No pude preparar la conexión.".to_string())?;
            let client = Client::new(key).map_err(|_| "La clave no es válida.".to_string())?;
            let message = rt
                .block_on(async { client.beta().messages().create(params).await })
                .map_err(|e| {
                    crate::log!("Claude ({what}): {}", friendly(&e));
                    friendly(&e)
                })?;
            match message.stop_reason {
                Some(BetaStopReason::Refusal) => {
                    Err("Claude prefirió no responder a eso.".into())
                }
                Some(BetaStopReason::SchemaEnforcementFailed) => {
                    Err("Claude no pudo dar una respuesta válida. Prueba otra vez.".into())
                }
                Some(BetaStopReason::MaxTokens) => Err("La respuesta quedó cortada.".into()),
                _ => Ok(message.text()),
            }
        })();
        if let Ok(mut g) = slot.lock() {
            *g = Some(result);
        }
        unsafe {
            let _ = PostMessageW(Some(HWND(target as *mut _)), msg, WPARAM(0), LPARAM(0));
        }
    });
}

fn base(system: &str, user: String, max_tokens: i64, effort: BetaEffortLevel) -> MessageCreateParams {
    MessageCreateParams::new(MODEL, [BetaMessageParam::user(user)], max_tokens)
        .system(system.to_string())
        .output_config(BetaOutputConfig::new().effort(effort))
        // If Claude declines, the API retries on a fallback model by itself.
        .add_beta(FALLBACK_BETA)
        .fallbacks(BetaFallbacksParam::Default)
}

/// The calendar's AI bar: turns what was typed into a JSON proposal (see `events`).
pub fn ask_calendar(key: String, user: String, slot: Slot, notify: HWND, msg: u32) {
    let params = base(
        crate::events::AI_SYSTEM,
        user,
        2000,
        BetaEffortLevel::Low,
    )
    .output_config(
        BetaOutputConfig::new()
            .effort(BetaEffortLevel::Low)
            .format(BetaJsonOutputFormat::new(crate::events::ai_schema())),
    );
    spawn(key, params, slot, notify, msg, "calendario");
}

const NOTE_SYSTEM: &str = "Escribes una sola línea para el cajón de apps del PC de Kyo, una \
creadora de contenido (VTuber, streams de videojuegos, edición de video y clases). Cada día \
toca algo distinto: un dato curioso y verdadero (ciencia, historia, animales, el mar, \
videojuegos, anime, arte) o un comentario amable sobre su día si tiene eventos. Español \
latinoamericano, cercano y natural, sin modismos de España, sin emojis, sin comillas, sin \
saludar y sin firmar. Máximo 120 caracteres. Solo la línea.";

/// The drawer's note of the day: one short line.
pub fn daily_note(key: String, context: String, slot: Slot, notify: HWND, msg: u32) {
    let params = base(NOTE_SYSTEM, context, 1000, BetaEffortLevel::Low);
    spawn(key, params, slot, notify, msg, "dato del día");
}
