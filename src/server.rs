//! Local web UI + JSON API on 127.0.0.1. Each request runs on its own thread.
use crate::standalone::LEVEL_KEYS;
use crate::util::{lk, log, Res};
use crate::{autoswitch, config, headset, standalone};
use serde_json::{json, Value};
use std::io::Read;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tiny_http::{Header, Method, Response, Server};

pub const HOST: &str = "127.0.0.1";
const INDEX: &str = include_str!("../assets/index.html");

pub fn port() -> u16 {
    std::env::var("PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(5810)
}

// ---- state -----------------------------------------------------------------------------------------------------
/// The USB exchange behind the headset card is the heaviest part of a poll, so share one result for 2 s.
static HS_CACHE: Mutex<Option<(Instant, Value)>> = Mutex::new(None);
fn headset_cached() -> Value {
    if let Some((t, v)) = lk(&HS_CACHE).clone() {
        if t.elapsed() < Duration::from_secs(2) {
            return v;
        }
    }
    let v = headset::get_headset().unwrap_or_else(|e| json!({ "available": false, "reason": e }));
    *lk(&HS_CACHE) = Some((Instant::now(), v.clone()));
    v
}
fn hs_reset() {
    *lk(&HS_CACHE) = None;
}

fn full_state() -> Value {
    json!({
        "win": autoswitch::view(), "speakerName": config::get().speakers_name, "headset": headset_cached(),
        "cinema": standalone::view(standalone::endpoint(false).as_ref()), "autostart": crate::autostart::enabled(),
        "setup": crate::setup::view(),
    })
}

/// Cinema on / off. It runs on Headset Autoswitch 7.1: on turns Headset Autoswitch 7.1 on, off turns it off again, so the sound goes straight to
/// the device with no added delay.
fn sound_mode(b: &Value) -> Res<Value> {
    let m = b["mode"].as_str().unwrap_or("normal");
    let level = b["level"].as_str().map(String::from).or_else(standalone::current_level).unwrap_or_else(|| "normal".into());
    let r = if m == "cinema" {
        crate::vout::set_sound_mode("cinema")?;
        if !crate::vout::enabled() {
            autoswitch::keep_current_output();
            crate::vout::set_enabled(true)?;
        }
        autoswitch::poll();
        standalone::on(&level)
    } else {
        if standalone::is_on() {
            let _ = standalone::off();
        }
        autoswitch::vout_off()
    };
    hs_reset();
    r
}

// ---- routes ----------------------------------------------------------------------------------------------------
fn route(key: &str, b: &Value) -> Res<Value> {
    match key {
        "GET /api/state" => Ok(full_state()),
        "POST /api/language" => crate::i18n::set(b["lang"].as_str().unwrap_or("")),
        "POST /api/headset" => { let r = headset::set_headset(b); hs_reset(); r }
        "POST /api/autoswitch" => autoswitch::set_enabled(b["on"] == true),
        "POST /api/vout" => if b["on"] == true { crate::vout::set_enabled(true).map(|_| autoswitch::poll()) } else { autoswitch::vout_off() },
        "POST /api/voutsink" => crate::vout::choose_sink(b["deviceId"].as_str()).map(|_| autoswitch::poll()),
        "POST /api/autostart" => crate::autostart::set(b["on"] == true).map(|_| json!({})),
        "POST /api/soundmode" => sound_mode(b),
        "POST /api/cinema" => sound_mode(&json!({ "mode": if b["on"] == true { "cinema" } else { "normal" }, "level": b["level"] })),
        "POST /api/cinematune" => standalone::tune(b).inspect(|_| { autoswitch::poll(); }),
        "POST /api/setupdevice" => crate::setup::start(),
        "POST /api/getcable" => std::process::Command::new("explorer").arg("https://vb-audio.com/Cable/").spawn().map(|_| json!({})).map_err(|e| e.to_string()),
        "POST /api/winoutput" => autoswitch::select(b["deviceId"].as_str().unwrap_or("")),
        "POST /api/devicechoice" => autoswitch::choose(b["role"].as_str().unwrap_or(""), b["deviceId"].as_str()),
        "POST /api/quit" => { std::thread::spawn(|| { crate::util::sleep_ms(100); quit(); }); Ok(json!({})) }
        _ => Err("not found".into()),
    }
}

pub fn quit() -> ! {
    crate::vout::shutdown();
    crate::util::sleep_ms(300);
    std::process::exit(0)
}

fn validate(key: &str, b: &Value) -> bool {
    let num = |v: &Value, lo: f64, hi: f64| v.as_f64().is_some_and(|x| x >= lo && x <= hi);
    let id = |v: &Value| {
        v.as_str().is_some_and(|s| {
            // ^\{[0-9.]+\}\.\{[0-9a-f-]{36}\}$
            let Some(rest) = s.strip_prefix('{') else { return false };
            let Some((a, rest)) = rest.split_once("}.{") else { return false };
            let Some(g) = rest.strip_suffix('}') else { return false };
            !a.is_empty() && a.chars().all(|c| c.is_ascii_digit() || c == '.') && g.len() == 36 && g.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
        })
    };
    match key {
        "POST /api/winoutput" => id(&b["deviceId"]),
        "POST /api/devicechoice" => (b["role"] == "headset" || b["role"] == "speakers") && (b["deviceId"].is_null() || id(&b["deviceId"])),
        "POST /api/language" => b["lang"].as_str().is_some_and(|l| l == "auto" || crate::i18n::LOCALES.iter().any(|(c, _, _)| *c == l)),
        "POST /api/autoswitch" | "POST /api/vout" | "POST /api/autostart" => b["on"].is_boolean(),
        "POST /api/voutsink" => b["deviceId"].is_null() || id(&b["deviceId"]),
        "POST /api/soundmode" => b["mode"].as_str().is_some_and(|m| crate::vout::SOUND_MODES.contains(&m)) && (b["level"].is_null() || b["level"].as_str().is_some_and(|l| LEVEL_KEYS.contains(&l))),
        "POST /api/getcable" | "POST /api/setupdevice" => true,
        "POST /api/cinema" => b["on"].is_boolean() && (b["level"].is_null() || b["level"].as_str().is_some_and(|l| LEVEL_KEYS.contains(&l))),
        "POST /api/cinematune" => (b["reset"].is_null() || b["reset"] == true) && ["distance", "immersion"].iter().all(|k| b[*k].is_null() || num(&b[*k], 0.0, 1.0)),
        "POST /api/headset" => headset::validate(b),
        _ => true,
    }
}

// ---- HTTP ------------------------------------------------------------------------------------------------------
fn hdr(k: &str, v: &str) -> Header {
    Header::from_bytes(k.as_bytes(), v.as_bytes()).unwrap()
}
fn respond(req: tiny_http::Request, code: u16, body: String, ctype: &str) {
    let r = Response::from_string(body).with_status_code(code).with_header(hdr("Content-Type", ctype)).with_header(hdr("Cache-Control", "no-store"));
    let _ = req.respond(r);
}
fn json_resp(req: tiny_http::Request, code: u16, v: Value) {
    respond(req, code, v.to_string(), "application/json");
}

fn handle(mut req: tiny_http::Request) {
    let port = port();
    let header = |name: &str| req.headers().iter().find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(name)).map(|h| h.value.as_str().to_string());
    // Block DNS-rebinding and cross-site requests: only our own host header and origin are accepted.
    let host = header("Host").unwrap_or_default();
    if host != format!("{HOST}:{port}") && host != format!("localhost:{port}") {
        return json_resp(req, 403, json!({ "error": "bad host" }));
    }
    let path = req.url().split('?').next().unwrap_or("/").to_string();
    let method = match req.method() { Method::Get => "GET", Method::Post => "POST", _ => "OTHER" };
    let key = format!("{method} {path}");
    if path.starts_with("/api/") {
        if route_unknown(&key) {
            return json_resp(req, 404, json!({ "error": "not found" }));
        }
        if method == "POST" {
            if header("X-Autoswitch-UI").as_deref() != Some("1") {
                return json_resp(req, 403, json!({ "error": "missing header" }));
            }
            if let Some(o) = header("Origin") {
                if o != format!("http://{HOST}:{port}") && o != format!("http://localhost:{port}") {
                    return json_resp(req, 403, json!({ "error": "bad origin" }));
                }
            }
        }
        let body = if method == "POST" {
            let mut s = String::new();
            if req.as_reader().take(100_001).read_to_string(&mut s).is_err() || s.len() > 100_000 {
                return json_resp(req, 502, json!({ "error": "body too large" }));
            }
            if s.is_empty() { json!({}) } else {
                match serde_json::from_str(&s) { Ok(v) => v, Err(e) => return json_resp(req, 502, json!({ "error": e.to_string() })) }
            }
        } else { json!({}) };
        if !validate(&key, &body) {
            return json_resp(req, 400, json!({ "error": "invalid input" }));
        }
        return match std::panic::catch_unwind(|| route(&key, &body)) {
            Ok(Ok(v)) => json_resp(req, 200, if v.is_null() { json!({}) } else { v }),
            Ok(Err(e)) => json_resp(req, 502, json!({ "error": e })),
            Err(_) => json_resp(req, 502, json!({ "error": "internal error" })),
        };
    }
    if method == "GET" && (path == "/" || path == "/index.html") {
        return respond(req, 200, INDEX.replacen("/*I18N*/", &crate::i18n::boot_script(), 1), "text/html; charset=utf-8");
    }
    respond(req, 404, "not found".into(), "text/plain")
}

fn route_unknown(key: &str) -> bool {
    const KNOWN: [&str; 15] = ["POST /api/setupdevice", "GET /api/state", "POST /api/language", "POST /api/headset", "POST /api/autoswitch", "POST /api/vout",
        "POST /api/voutsink", "POST /api/autostart", "POST /api/soundmode", "POST /api/cinematune", "POST /api/getcable", "POST /api/winoutput",
        "POST /api/devicechoice", "POST /api/quit", "POST /api/cinema"];
    !KNOWN.contains(&key)
}

/// Binds the port and starts the background watchers. Returns an error when the port is taken (another instance / the old app).
pub fn start() -> Res<()> {
    let server = Server::http((HOST, port())).map_err(|e| {
        log(&format!("server error: {e}"));
        format!("{HOST}:{} is in use ({e})", port())
    })?;
    std::thread::spawn(move || {
        for req in server.incoming_requests() {
            std::thread::spawn(move || handle(req));
        }
    });
    // Headset on/off -> Windows output, and cinema mode follows the output.
    crate::vout::start();
    if crate::vout::enabled() && crate::vout::sound_mode() == "normal" {
        let _ = autoswitch::vout_off(); // Headset Autoswitch 7.1 only runs with cinema mode
    }
    std::thread::spawn(|| loop {
        let v = autoswitch::poll();
        standalone::follow(&v);
        crate::util::sleep_ms(2000);
    });
    Ok(())
}
