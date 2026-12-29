//! In-memory logging regressions: no HTTP requests or real credentials.
use async_trait::async_trait;
use http::{Request, Response, StatusCode};
use rustify::{
    client::Client,
    endpoint::{Endpoint, MiddleWare},
    enums::{RequestMethod, RequestType, ResponseType},
    errors::ClientError,
    http::{build_request, build_url},
};
use std::{
    io::{self, Write},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
};
use tracing::Level;
use tracing_subscriber::fmt::{format::FmtSpan, MakeWriter};

const BASE: &str = "https://validation.invalid/FAKE_BASE_TOKEN";
const PATH: &str = "items/FAKE_PATH_TOKEN";
const QUERY: &str = "credential=FAKE_QUERY_TOKEN";
const URI: &str =
    "https://validation.invalid/FAKE_BASE_TOKEN/items/FAKE_PATH_TOKEN?credential=FAKE_QUERY_TOKEN";
const ENCODED_URI: &str =
    "https://validation.invalid/%46AKE_ENCODED_TOKEN/items?credential=%46AKE_QUERY_TOKEN";
const BODY: &[u8] = b"FAKE_BODY_TOKEN";
const HEADER: &str = "FAKE_HEADER_TOKEN";
const REPLY: &[u8] = b"FAKE_RESPONSE_TOKEN";

#[derive(Clone, Default)]
struct Capture(Arc<Mutex<Vec<u8>>>);

struct CaptureWriter(Capture);

impl Write for CaptureWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let Capture(output) = &self.0;
        output.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for Capture {
    type Writer = CaptureWriter;

    fn make_writer(&'a self) -> Self::Writer {
        CaptureWriter(self.clone())
    }
}

fn capture<T>(new_spans: bool, level: Level, f: impl FnOnce() -> T) -> (T, String) {
    let output = Capture::default();
    let mut subscriber = tracing_subscriber::fmt()
        .with_max_level(level)
        .with_ansi(false)
        .without_time()
        .with_target(false)
        .with_writer(output.clone());
    if new_spans {
        subscriber = subscriber.with_span_events(FmtSpan::NEW);
    }
    // Otherwise leave the actual formatter's default span-event configuration.
    let result = tracing::subscriber::with_default(subscriber.finish(), f);
    let logs = String::from_utf8(output.0.lock().unwrap().clone()).unwrap();
    (result, logs)
}

fn assert_private_data_absent(logs: &str) {
    for marker in [
        "RUSTIFY_BASE_ONLY_FAKE_52D7",
        "RUSTIFY_PATH_ONLY_FAKE_A19C",
        "FAKE_BASE_TOKEN",
        "FAKE_PATH_TOKEN",
        "FAKE_QUERY_TOKEN",
        "%46AKE_QUERY_TOKEN",
        "FAKE_ENCODED_TOKEN",
        "%46AKE_ENCODED_TOKEN",
        "FAKE_REPLACED_TOKEN",
        "FAKE_BODY_TOKEN",
        "FAKE_HEADER_TOKEN",
        "FAKE_RESPONSE_TOKEN",
    ] {
        assert!(
            !logs.contains(marker),
            "{} appeared in formatted output: {}",
            marker,
            logs
        );
    }
}

fn assert_request(req: &Request<Vec<u8>>, uri: &str, header: bool) {
    assert_eq!(req.uri().to_string(), uri);
    assert_eq!(req.method(), "POST");
    assert_eq!(req.body().as_slice(), BODY);
    assert_eq!(
        req.headers()
            .get("x-api-key")
            .map(|value| value.to_str().unwrap()),
        header.then_some(HEADER),
    );
}

#[test]
fn original_base_path_values_are_not_formatted() {
    let (request, logs) = capture(true, Level::INFO, || {
        build_request(
            "https://validation.invalid/RUSTIFY_BASE_ONLY_FAKE_52D7",
            "items/RUSTIFY_PATH_ONLY_FAKE_A19C",
            RequestMethod::GET,
            None,
            Some(b"ordinary-body".to_vec()),
        )
        .unwrap()
    });
    assert_eq!(
        request.uri().to_string(),
        "https://validation.invalid/RUSTIFY_BASE_ONLY_FAKE_52D7/items/RUSTIFY_PATH_ONLY_FAKE_A19C",
    );
    assert_eq!(request.method(), "GET");
    assert_eq!(request.body().as_slice(), b"ordinary-body");
    assert!(logs.contains("build_request"));
    assert!(logs.contains("build_url"));
    assert!(logs.contains("method=GET"));
    assert_private_data_absent(&logs);
}

#[test]
fn request_helpers_do_not_format_url_or_body_data() {
    for (base, path, query, expected) in [
        (
            "https://validation.invalid/api",
            "items",
            None,
            "https://validation.invalid/api/items",
        ),
        (BASE, PATH, Some(QUERY), URI),
        (
            "https://validation.invalid/api?credential=FAKE_REPLACED_TOKEN",
            "items",
            Some("public=yes"),
            "https://validation.invalid/api/items?public=yes",
        ),
        (
            "https://validation.invalid/api?credential=FAKE_QUERY_TOKEN",
            "items",
            None,
            "https://validation.invalid/api/items?credential=FAKE_QUERY_TOKEN",
        ),
        (
            "https://validation.invalid/%46AKE_ENCODED_TOKEN",
            "items",
            Some("credential=%46AKE_QUERY_TOKEN"),
            ENCODED_URI,
        ),
    ] {
        let (url, logs) = capture(true, Level::INFO, || {
            build_url(base, path, query.map(str::to_owned)).unwrap()
        });
        assert_eq!(url.to_string(), expected);
        assert!(logs.contains("build_url"));
        assert_private_data_absent(&logs);

        let (request, logs) = capture(true, Level::INFO, || {
            build_request(
                base,
                path,
                RequestMethod::POST,
                query.map(str::to_owned),
                Some(BODY.to_vec()),
            )
            .unwrap()
        });
        assert_request(&request, expected, false);
        assert!(logs.contains("build_request"));
        assert!(logs.contains("method=POST"));
        assert_private_data_absent(&logs);
    }
}

struct PrivateEndpoint;

impl Endpoint for PrivateEndpoint {
    type Response = ();
    const REQUEST_BODY_TYPE: RequestType = RequestType::JSON;
    const RESPONSE_BODY_TYPE: ResponseType = ResponseType::JSON;

    fn path(&self) -> String {
        PATH.to_owned()
    }

    fn method(&self) -> RequestMethod {
        RequestMethod::POST
    }

    fn query(&self) -> Result<Option<String>, ClientError> {
        Ok(Some(QUERY.to_owned()))
    }

    fn body(&self) -> Result<Option<Vec<u8>>, ClientError> {
        Ok(Some(BODY.to_vec()))
    }
}

struct AddHeader;

impl MiddleWare for AddHeader {
    fn request<E: Endpoint>(&self, _: &E, req: &mut Request<Vec<u8>>) -> Result<(), ClientError> {
        req.headers_mut()
            .insert("x-api-key", HEADER.parse().unwrap());
        Ok(())
    }

    fn response<E: Endpoint>(&self, _: &E, _: &mut Response<Vec<u8>>) -> Result<(), ClientError> {
        Ok(())
    }
}

#[test]
fn endpoint_and_middleware_construction_do_not_format_private_data() {
    let endpoint = PrivateEndpoint;
    let (url, logs) = capture(true, Level::INFO, || endpoint.url(BASE).unwrap());
    assert_eq!(url.to_string(), URI);
    assert_private_data_absent(&logs);

    let (request, logs) = capture(true, Level::INFO, || endpoint.request(BASE).unwrap());
    assert_request(&request, URI, false);
    assert!(logs.contains("method=POST"));
    assert_private_data_absent(&logs);

    let middleware = AddHeader;
    let endpoint = endpoint.with_middleware(&middleware);
    let (url, logs) = capture(true, Level::INFO, || endpoint.url(BASE).unwrap());
    assert_eq!(url.to_string(), URI);
    assert_private_data_absent(&logs);

    let (request, logs) = capture(true, Level::INFO, || endpoint.request(BASE).unwrap());
    assert_request(&request, URI, true);
    assert!(logs.contains("method=POST"));
    assert_private_data_absent(&logs);
}

// An honest public Client: validates the real request and returns a local response.
struct MemoryClient {
    expected_uri: &'static str,
    status: StatusCode,
    sends: AtomicUsize,
}

impl MemoryClient {
    fn reply(&self, req: Request<Vec<u8>>) -> Result<Response<Vec<u8>>, ClientError> {
        assert_request(&req, self.expected_uri, true);
        self.sends.fetch_add(1, Ordering::Relaxed);
        Ok(Response::builder()
            .status(self.status)
            .body(REPLY.to_vec())
            .unwrap())
    }
}

#[async_trait]
impl Client for MemoryClient {
    async fn send(&self, req: Request<Vec<u8>>) -> Result<Response<Vec<u8>>, ClientError> {
        self.reply(req)
    }

    fn base(&self) -> &str {
        BASE
    }
}

#[cfg(feature = "blocking")]
impl rustify::blocking::client::Client for MemoryClient {
    fn send(&self, req: Request<Vec<u8>>) -> Result<Response<Vec<u8>>, ClientError> {
        self.reply(req)
    }

    fn base(&self) -> &str {
        BASE
    }
}

fn check_execution(
    run: impl Fn(&MemoryClient, Request<Vec<u8>>) -> Result<Response<Vec<u8>>, ClientError>,
) {
    for uri in [URI, ENCODED_URI] {
        for (status, new_spans, level) in [
            (StatusCode::OK, true, Level::DEBUG),
            (StatusCode::SERVICE_UNAVAILABLE, false, Level::INFO),
        ] {
            let client = MemoryClient {
                expected_uri: uri,
                status,
                sends: AtomicUsize::new(0),
            };
            // Build outside the subscriber to isolate the default execute span.
            let request = Request::builder()
                .method("POST")
                .uri(uri)
                .header("x-api-key", HEADER)
                .body(BODY.to_vec())
                .unwrap();
            let (result, logs) = capture(new_spans, level, || run(&client, request));
            assert_eq!(client.sends.load(Ordering::Relaxed), 1);
            assert!(logs.contains("execute"));
            assert!(logs.contains("method=POST"));
            assert_private_data_absent(&logs);
            if status == StatusCode::OK {
                let response = result.unwrap();
                assert_eq!(response.status(), status);
                assert_eq!(response.body().as_slice(), REPLY);
                assert!(logs.contains(&format!("body_len={}", BODY.len())));
                assert!(logs.contains("status=200"));
                assert!(logs.contains(&format!("response_len={}", REPLY.len())));
                assert!(logs.contains("is_error=false"));
            } else {
                let error = result.unwrap_err();
                assert_eq!(error.to_string(), "Server returned error");
                match error {
                    ClientError::ServerResponseError { code, content } => {
                        assert_eq!(code, 503);
                        assert_eq!(
                            content.as_deref(),
                            Some(std::str::from_utf8(REPLY).unwrap())
                        );
                    }
                    other => panic!("unexpected error class: {}", other),
                }
                // Default fmt emits the ERROR event with its current INFO span.
                assert!(logs.contains("Server returned error"));
            }
        }
    }
}

#[test]
fn async_execute_preserves_diagnostics_without_private_data() {
    check_execution(|client, request| tokio_test::block_on(Client::execute(client, request)));
}

#[cfg(feature = "blocking")]
#[test]
fn blocking_execute_preserves_diagnostics_without_private_data() {
    check_execution(|client, request| rustify::blocking::client::Client::execute(client, request));
}
