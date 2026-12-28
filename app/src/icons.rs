//! `http://icon.localhost/<file or entry of the start menu>` answers with its icon. On Linux the address begins with
//! `icon://localhost/`.

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use everyswitch_core::icons::{self, Picture};
use tauri::http::{Request, Response, StatusCode, header};
use tauri::{Builder, UriSchemeResponder, Wry};

const SIZE: u32 = 48;
/// The shell of Windows is slow, and hundreds of icons may be asked for at once.
const WORKERS: usize = 3;

type Job = (String, UriSchemeResponder);

static JOBS: LazyLock<Sender<Job>> = LazyLock::new(|| {
    let (sender, jobs) = mpsc::channel();
    let jobs = Arc::new(Mutex::new(jobs));
    for _ in 0..WORKERS {
        let jobs = jobs.clone();
        std::thread::spawn(move || {
            #[cfg(windows)]
            everyswitch_core::win::on_shell_thread(|| work(&jobs));
            #[cfg(not(windows))]
            work(&jobs);
        });
    }
    sender
});

pub fn register(builder: Builder<Wry>) -> Builder<Wry> {
    builder.register_asynchronous_uri_scheme_protocol("icon", |_, request: Request<Vec<u8>>, responder| {
        let source = decode(request.uri().path().trim_start_matches('/'));
        if let Err(error) = JOBS.send((source, responder)) {
            error.0.1.respond(answer(None));
        }
    })
}

fn work(jobs: &Mutex<Receiver<Job>>) {
    static KNOWN: LazyLock<Mutex<HashMap<String, Option<Picture>>>> = LazyLock::new(Mutex::default);
    loop {
        let job = jobs.lock().unwrap_or_else(PoisonError::into_inner).recv();
        let Ok((source, responder)) = job else { return };
        let known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner).get(&source).cloned();
        let icon = known.unwrap_or_else(|| {
            let icon = icons::read(&source, SIZE);
            KNOWN.lock().unwrap_or_else(PoisonError::into_inner).insert(source, icon.clone());
            icon
        });
        responder.respond(answer(icon));
    }
}

fn answer(icon: Option<Picture>) -> Response<Vec<u8>> {
    let (status, kind, body) = match icon {
        Some(icon) => (StatusCode::OK, icon.kind, icon.data),
        None => (StatusCode::NOT_FOUND, "text/plain", Vec::new()),
    };
    let mut response = Response::new(body);
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, header::HeaderValue::from_static(kind));
    headers.insert(header::CACHE_CONTROL, header::HeaderValue::from_static("max-age=3600"));
    response
}

/// Undoes `encodeURIComponent`.
fn decode(text: &str) -> String {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((&first, after)) = rest.split_first() {
        let code = after.get(..2).filter(|_| first == b'%').and_then(|hex| std::str::from_utf8(hex).ok());
        match code.and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
            Some(byte) => {
                bytes.push(byte);
                rest = &after[2..];
            }
            None => {
                bytes.push(first);
                rest = after;
            }
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_decoded() {
        assert_eq!(decode("C%3A%5CProgram%20Files%5C%C3%87a%C4%9F%5Cx.exe"), r"C:\Program Files\Çağ\x.exe");
        assert_eq!(decode("a%zz%4"), "a%zz%4");
        assert_eq!(decode(""), "");
    }
}
