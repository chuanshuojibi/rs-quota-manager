//! 监控进程只接收由 wire 类型限定的数字和枚举，不连接管理后台。
mod report;
mod view;
#[path = "../../backend/src/ops/wire.rs"]
mod wire;
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier, password_hash::SaltString};
use axum::{
    Form, Json, Router,
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, StatusCode as Code, header},
    response::{Html, IntoResponse, Redirect, Response},
    routing::{get, post},
};
use rand_core::{OsRng, RngCore};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    env,
    sync::{Arc, Mutex},
};
use subtle::ConstantTimeEq;
use wire::*;
const DAY: i64 = 86_400_000;
fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}
fn hash(v: &str) -> String {
    format!("{:x}", Sha256::digest(v.as_bytes()))
}
struct Inner {
    db: Mutex<Connection>,
    password: String,
    write: String,
    limits: Mutex<Vec<i64>>,
}
type App = Arc<Inner>;
fn setup(db: Connection, password: String, write: String) -> App {
    db.execute_batch("PRAGMA journal_mode=WAL;
 CREATE TABLE IF NOT EXISTS sessions(id TEXT PRIMARY KEY,expire INTEGER);
 CREATE TABLE IF NOT EXISTS samples(at INTEGER PRIMARY KEY,data TEXT);
 CREATE TABLE IF NOT EXISTS events(id INTEGER PRIMARY KEY AUTOINCREMENT,at INTEGER,kind TEXT,level INTEGER,n INTEGER,UNIQUE(at,kind));
 CREATE TABLE IF NOT EXISTS reports(day INTEGER PRIMARY KEY,data TEXT);").unwrap();
    Arc::new(Inner {
        db: Mutex::new(db),
        password,
        write,
        limits: Mutex::new(vec![]),
    })
}
fn session(h: &HeaderMap) -> String {
    hash(
        h.get(header::COOKIE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .split(';')
            .find_map(|c| c.trim().strip_prefix("__Host-monitor="))
            .unwrap_or(""),
    )
}
fn valid(app: &App, h: &HeaderMap) -> bool {
    app.db
        .lock()
        .unwrap()
        .query_row(
            "SELECT 1 FROM sessions WHERE id=? AND expire>?",
            params![session(h), now()],
            |_| Ok(()),
        )
        .is_ok()
}
#[derive(Deserialize)]
struct Login {
    password: String,
}
async fn login(State(a): State<App>, Form(f): Form<Login>) -> Response {
    let t = now();
    {
        let mut list = a.limits.lock().unwrap();
        list.retain(|x| t - *x < 60000);
        if list.len() >= 8 {
            return Code::TOO_MANY_REQUESTS.into_response();
        }
        list.push(t);
    }
    let pass = a.password.clone();
    if !tokio::task::spawn_blocking(move || {
        PasswordHash::new(&pass).is_ok_and(|p| {
            Argon2::default()
                .verify_password(f.password.as_bytes(), &p)
                .is_ok()
        })
    })
    .await
    .unwrap_or(false)
    {
        return (Code::UNAUTHORIZED, Html(view::LOGIN)).into_response();
    }
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    let id = format!("{:x}", Sha256::digest(bytes));
    if a.db
        .lock()
        .unwrap()
        .execute(
            "INSERT INTO sessions VALUES (?,?)",
            params![hash(&id), t + 30 * DAY],
        )
        .is_err()
    {
        return Code::INTERNAL_SERVER_ERROR.into_response();
    }
    (
        [(
            header::SET_COOKIE,
            format!(
                "__Host-monitor={id}; Path=/; HttpOnly; Secure; SameSite=Strict; Max-Age=2592000"
            ),
        )],
        Redirect::to("/"),
    )
        .into_response()
}
async fn logout(State(a): State<App>, h: HeaderMap) -> Response {
    let _ =
        a.db.lock()
            .unwrap()
            .execute("DELETE FROM sessions WHERE id=?", [session(&h)]);
    (
        [(
            header::SET_COOKIE,
            "__Host-monitor=; Path=/; HttpOnly; Secure; SameSite=Strict; Max-Age=0",
        )],
        Redirect::to("/login"),
    )
        .into_response()
}
fn append(db: &Connection, e: &Alert) -> rusqlite::Result<()> {
    db.execute(
        "INSERT OR IGNORE INTO events(at,kind,level,n) VALUES (?,?,?,?)",
        params![
            e.at,
            serde_json::to_string(&e.kind).unwrap(),
            e.level,
            e.count
        ],
    )?;
    Ok(())
}
fn latest(db: &Connection) -> rusqlite::Result<Option<Snapshot>> {
    let s: Option<String> = db
        .query_row(
            "SELECT data FROM samples ORDER BY at DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?;
    Ok(s.and_then(|x| serde_json::from_str(&x).ok()))
}
fn insert(db: &mut Connection, mut s: Snapshot, t: i64) -> rusqlite::Result<Code> {
    if s.at < t - DAY
        || s.at > t + 60000
        || s.changes.len() > 256
        || s.alerts.len() > 7
        || s.changes
            .iter()
            .chain(&s.alerts)
            .any(|a| a.level > 3 || a.kind == Kind::Offline || a.at > s.at || a.at < 0)
        || !(0.0..=1.).contains(&s.summary.coverage)
    {
        return Ok(Code::BAD_REQUEST);
    }
    let tx = db.transaction()?;
    if let Some(prev) = latest(&tx)? {
        if prev.at >= s.at {
            return Ok(if prev.at == s.at {
                Code::NO_CONTENT
            } else {
                Code::CONFLICT
            });
        }
        if s.at - prev.at >= 900000 {
            append(
                &tx,
                &Alert {
                    at: prev.at + 900000,
                    kind: Kind::Offline,
                    level: 3,
                    count: 1,
                },
            )?;
            append(
                &tx,
                &Alert {
                    at: s.at.max(prev.at + 900001),
                    kind: Kind::Offline,
                    level: 0,
                    count: 1,
                },
            )?;
        }
    }
    for e in s.changes.drain(..).chain(s.alerts.iter().copied()) {
        append(&tx, &e)?
    }
    tx.execute(
        "INSERT INTO samples VALUES (?,?)",
        params![s.at, serde_json::to_string(&s).unwrap()],
    )?;
    // Ingest accepts up to 24h of delay, so only yesterday can already be published.
    if report::day(s.at) < report::day(t - 9 * 3600000) {
        tx.execute("DELETE FROM reports WHERE day=?", [report::day(s.at)])?;
    }
    tx.commit()?;
    Ok(Code::NO_CONTENT)
}
async fn ingest(State(a): State<App>, h: HeaderMap, Json(s): Json<Snapshot>) -> Code {
    let token = h
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|x| x.strip_prefix("Bearer "))
        .unwrap_or("");
    if !bool::from(hash(token).as_bytes().ct_eq(a.write.as_bytes())) {
        return Code::UNAUTHORIZED;
    }
    insert(&mut a.db.lock().unwrap(), s, now()).unwrap_or(Code::INTERNAL_SERVER_ERROR)
}
async fn page(State(a): State<App>, h: HeaderMap, uri: axum::http::Uri) -> Response {
    let api = uri.path() == "/api/v1/feed";
    if !valid(&a, &h) {
        return if api {
            Code::UNAUTHORIZED.into_response()
        } else {
            Redirect::to("/login").into_response()
        };
    }
    let result = {
        let db = a.db.lock().unwrap();
        if api {
            report::feed(&db, now())
        } else {
            report::page_data(&db, now(), uri.path())
        }
    };
    match result {
        Ok(feed) => {
            if api {
                Json(feed).into_response()
            } else {
                Html(view::render(&feed, uri.path())).into_response()
            }
        }
        Err(_) => Code::INTERNAL_SERVER_ERROR.into_response(),
    }
}
fn router(app: App) -> Router {
    Router::new().route("/health",get(||async{"ok"})).route("/login",get(||async{Html(view::LOGIN)}).post(login)).route("/logout",post(logout))
 .route("/",get(page)).route("/alerts",get(page)).route("/reports",get(page)).route("/api/v1/feed",get(page)).route("/api/v1/snapshots",post(ingest))
 .layer(DefaultBodyLimit::max(65536))
 .layer(axum::middleware::map_response(|mut res:Response|async move{
 let h=res.headers_mut();
 h.insert(header::CACHE_CONTROL,"no-store".parse().unwrap());
 h.insert(header::CONTENT_SECURITY_POLICY,"default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'none'; form-action 'self'; base-uri 'none'".parse().unwrap());
 h.insert(header::X_CONTENT_TYPE_OPTIONS,"nosniff".parse().unwrap());
 res
 })).with_state(app)
}
#[tokio::main]
async fn main() {
    let mode = env::args().nth(1).unwrap_or_default();
    if mode == "hash-password" {
        let mut s = String::new();
        std::io::stdin().read_line(&mut s).unwrap();
        let p = s.trim_end();
        assert!(p.len() >= 12, "口令至少 12 字节");
        println!(
            "{}",
            Argon2::default()
                .hash_password(p.as_bytes(), &SaltString::generate(&mut OsRng))
                .unwrap()
        );
        return;
    }
    let db = Connection::open(env::var("MONITOR_DB").unwrap_or("monitor.db".into())).unwrap();
    if mode == "revoke" {
        db.execute("DELETE FROM sessions", []).unwrap();
        return;
    }
    let password = env::var("MONITOR_PASSWORD_HASH").expect("缺少只读口令摘要");
    assert!(PasswordHash::new(&password).is_ok() && password.starts_with("$argon2id$"));
    let token = env::var("MONITOR_WRITE_TOKEN").expect("缺少写入密钥");
    assert!(token.len() >= 32);
    let app = setup(db, password, hash(&token));
    let a = app.clone();
    tokio::spawn(async move {
        loop {
            if report::maintain(&a.db.lock().unwrap(), now()).is_err() {
                eprintln!("监控数据库维护失败");
            }
            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
        }
    });
    let listener =
        tokio::net::TcpListener::bind(env::var("MONITOR_BIND").unwrap_or("127.0.0.1:8787".into()))
            .await
            .unwrap();
    axum::serve(listener, router(app)).await.unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;
    #[test]
    fn duplicate_outage_recovery_backfill() {
        let app = setup(
            Connection::open_in_memory().unwrap(),
            String::new(),
            String::new(),
        );
        let mut db = app.db.lock().unwrap();
        let t = 22000 * DAY;
        let mut s = Snapshot {
            at: t,
            ..Default::default()
        };
        assert_eq!(insert(&mut db, s.clone(), t).unwrap(), Code::NO_CONTENT);
        insert(&mut db, s.clone(), t).unwrap();
        s.at = t - 1;
        assert_eq!(insert(&mut db, s.clone(), t).unwrap(), Code::CONFLICT);
        let f = report::feed(&db, t + 900000).unwrap();
        assert_eq!(f["stale"], true);
        assert_eq!(f["events"][0]["kind"], "offline");
        s.at = t + 1000000;
        insert(&mut db, s, t + 1000000).unwrap();
        let f = report::feed(&db, t + 1000000).unwrap();
        assert_eq!(f["events"][0]["level"], 0);
        assert_eq!(f["events"].as_array().unwrap().len(), 2);
        assert_eq!(
            report::feed(&db, t + DAY + 3599999).unwrap()["reports"],
            json!([])
        );
        let f = report::feed(&db, t + DAY + 3600000).unwrap();
        assert_eq!(f["reports"][0]["count"], 2);
        assert_eq!(
            report::feed(&db, t + DAY + 3600000).unwrap()["reports"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
    }
    #[tokio::test]
    async fn independent_permissions() {
        let pw = Argon2::default()
            .hash_password(b"local-test-only", &SaltString::generate(&mut OsRng))
            .unwrap()
            .to_string();
        let r = router(setup(
            Connection::open_in_memory().unwrap(),
            pw,
            hash("local-only"),
        ));
        let call = |path: &str, body: String, cookie: &str, token: &str| {
            r.clone().oneshot(
                Request::builder()
                    .method(if body.is_empty() { "GET" } else { "POST" })
                    .uri(path)
                    .header("cookie", cookie)
                    .header("authorization", token)
                    .header(
                        "content-type",
                        if path == "/login" {
                            "application/x-www-form-urlencoded"
                        } else {
                            "application/json"
                        },
                    )
                    .body(Body::from(body))
                    .unwrap(),
            )
        };
        assert_eq!(
            call("/api/v1/feed", "".into(), "", "Bearer local-only")
                .await
                .unwrap()
                .status(),
            Code::UNAUTHORIZED
        );
        let reply = call("/login", "password=local-test-only".into(), "", "")
            .await
            .unwrap();
        let cookie = reply.headers()["set-cookie"].to_str().unwrap();
        assert!(cookie.contains("HttpOnly; Secure; SameSite=Strict"));
        let s = Snapshot {
            at: now(),
            ..Default::default()
        };
        let body = json!(s).to_string();
        assert_eq!(
            call("/api/v1/snapshots", body.clone(), cookie, "")
                .await
                .unwrap()
                .status(),
            Code::UNAUTHORIZED
        );
        assert_eq!(
            call("/api/v1/snapshots", body, "", "Bearer local-only")
                .await
                .unwrap()
                .status(),
            Code::NO_CONTENT
        );
        let mut v = json!(s);
        v["id"] = json!("private@example.invalid");
        assert_eq!(
            call("/api/v1/snapshots", v.to_string(), "", "Bearer local-only")
                .await
                .unwrap()
                .status(),
            Code::UNPROCESSABLE_ENTITY
        );
        for page in ["/", "/reports", "/alerts", "/api/v1/feed"] {
            assert_eq!(
                call(page, "".into(), cookie, "").await.unwrap().status(),
                Code::OK
            );
        }
        call("/logout", "x".into(), cookie, "").await.unwrap();
        assert_eq!(
            call("/api/v1/feed", "".into(), cookie, "")
                .await
                .unwrap()
                .status(),
            Code::UNAUTHORIZED
        );
    }
}
