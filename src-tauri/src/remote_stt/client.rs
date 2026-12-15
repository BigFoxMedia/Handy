//! HTTP client for OpenAI-compatible speech-to-text endpoints.

use crate::remote_stt::wav::encode_f32_to_wav_bytes;
use crate::settings::TranscriptionProvider;
use log::{debug, warn};
use reqwest::header::{HeaderMap, HeaderValue, AUTHORIZATION, USER_AGENT};
use reqwest::multipart::{Form, Part};
use serde::Deserialize;
use std::time::Duration;

const HEALTH_TIMEOUT: Duration = Duration::from_secs(2);
const TRANSCRIBE_TIMEOUT: Duration = Duration::from_secs(90);
const PREVIEW_TIMEOUT: Duration = Duration::from_secs(10);
const SAMPLE_RATE: u32 = 16_000;
const TRANSCRIBE_MAX_ATTEMPTS: usize = 3;
const TRANSCRIBE_RETRY_DELAY: Duration = Duration::from_secs(1);

#[derive(Debug, Clone)]
pub struct RemoteTranscribeOptions {
    pub model: String,
    /// `None` or `"auto"` → omit the `language` field; let the server decide.
    pub language: Option<String>,
    /// Joined with `, ` and sent as the `prompt` field for vocabulary biasing.
    pub custom_words: Vec<String>,
    /// If true, hit `/audio/translations` instead of `/audio/transcriptions`.
    pub translate_to_english: bool,
}

#[derive(Debug, Deserialize)]
struct TranscriptionResponse {
    text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteTranscription {
    pub text: String,
    /// The server's detected/forced language when it reports one.
    pub language: Option<String>,
}

fn build_headers(api_key: &str) -> Result<HeaderMap, String> {
    let mut headers = HeaderMap::new();
    headers.insert(USER_AGENT, HeaderValue::from_static("Handy/1.0"));
    if !api_key.is_empty() {
        headers.insert(
            AUTHORIZATION,
            HeaderValue::from_str(&format!("Bearer {api_key}"))
                .map_err(|e| format!("Invalid Authorization header: {e}"))?,
        );
    }
    Ok(headers)
}

fn build_client(api_key: &str, timeout: Duration) -> Result<reqwest::Client, String> {
    let headers = build_headers(api_key)?;
    reqwest::Client::builder()
        .default_headers(headers)
        .timeout(timeout)
        .build()
        .map_err(|e| format!("Failed to build HTTP client: {e}"))
}

fn base(provider: &TranscriptionProvider) -> &str {
    provider.base_url.trim_end_matches('/')
}

/// The value to send as the `language` form field. `None`, empty and `auto`
/// are omitted so the server detects.
fn form_language(language: Option<&str>) -> Option<String> {
    let language = language?.trim();
    if language.is_empty() || language.eq_ignore_ascii_case("auto") {
        return None;
    }
    let lower = language.to_ascii_lowercase();
    Some(crate::managers::model::canonical_language_code(&lower).to_string())
}

fn sanitized_url_for_log(url: &str) -> &str {
    url.split_once('?').map(|(base, _)| base).unwrap_or(url)
}

fn health_url(provider: &TranscriptionProvider) -> String {
    let endpoint = provider.health_endpoint.as_deref().unwrap_or("/models");
    format!("{}{}", base(provider), endpoint)
}

fn transcribe_url(provider: &TranscriptionProvider, translate: bool) -> String {
    let path = if translate {
        "/audio/translations"
    } else {
        "/audio/transcriptions"
    };
    format!("{}{}", base(provider), path)
}

/// Cheap availability check against `{base_url}/models` (or a custom path).
/// Returns Ok(()) on 2xx, Err otherwise. Used by the health monitor and as the
/// pre-flight check before each transcription.
pub async fn health_check(provider: &TranscriptionProvider, api_key: &str) -> Result<(), String> {
    if provider.base_url.trim().is_empty() {
        return Err("Provider base URL is empty".to_string());
    }
    let url = health_url(provider);
    debug!(
        "Remote STT health check: GET {}",
        sanitized_url_for_log(&url)
    );
    let client = build_client(api_key, HEALTH_TIMEOUT)?;
    let response = client
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("Health check request failed: {e}"))?;
    if response.status().is_success() {
        Ok(())
    } else {
        Err(format!("Health check returned HTTP {}", response.status()))
    }
}

/// One failed remote attempt, with whether another attempt is worth making.
struct AttemptError {
    message: String,
    retryable: bool,
}

impl AttemptError {
    fn permanent(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            retryable: false,
        }
    }

    fn transient(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            retryable: true,
        }
    }
}

fn retryable_status(status: reqwest::StatusCode) -> bool {
    status.is_server_error() || status == reqwest::StatusCode::REQUEST_TIMEOUT
}

fn retryable_request_error(error: &reqwest::Error) -> bool {
    error.is_timeout() || error.is_connect() || error.is_body() || error.is_decode()
}

/// Send PCM f32 audio to the remote endpoint and return the transcription plus
/// the server's reported language when present. Transient failures are retried
/// a bounded number of times; HTTP client errors (400/401/403/404/413/422 and
/// similar) are returned at once.
pub async fn transcribe(
    provider: &TranscriptionProvider,
    api_key: &str,
    audio: &[f32],
    options: &RemoteTranscribeOptions,
) -> Result<RemoteTranscription, String> {
    let mut last_message = String::new();
    for attempt in 1..=TRANSCRIBE_MAX_ATTEMPTS {
        match transcribe_once(provider, api_key, audio, options, TRANSCRIBE_TIMEOUT).await {
            Ok(result) => return Ok(result),
            Err(error) => {
                last_message = error.message;
                if !error.retryable || attempt == TRANSCRIBE_MAX_ATTEMPTS {
                    break;
                }
                warn!(
                    "Remote STT attempt {} failed; retrying in {:?}: {}",
                    attempt, TRANSCRIBE_RETRY_DELAY, last_message
                );
                tokio::time::sleep(TRANSCRIBE_RETRY_DELAY).await;
            }
        }
    }
    Err(last_message)
}

/// Preview decodes use a shorter timeout so a slow endpoint cannot hold the
/// live overlay for the whole recording. Preview failures never fall back.
pub async fn transcribe_preview(
    provider: &TranscriptionProvider,
    api_key: &str,
    audio: &[f32],
    options: &RemoteTranscribeOptions,
) -> Result<RemoteTranscription, String> {
    transcribe_once(provider, api_key, audio, options, PREVIEW_TIMEOUT)
        .await
        .map_err(|error| error.message)
}

async fn transcribe_once(
    provider: &TranscriptionProvider,
    api_key: &str,
    audio: &[f32],
    options: &RemoteTranscribeOptions,
    timeout: Duration,
) -> Result<RemoteTranscription, AttemptError> {
    if provider.base_url.trim().is_empty() {
        return Err(AttemptError::permanent("Provider base URL is empty"));
    }
    if options.model.trim().is_empty() {
        return Err(AttemptError::permanent("Remote model name is empty"));
    }

    let wav = encode_f32_to_wav_bytes(audio, SAMPLE_RATE).map_err(AttemptError::permanent)?;
    let url = transcribe_url(provider, options.translate_to_english);
    debug!(
        "Remote STT POST {} (model={}, audio_bytes={}, translate={})",
        sanitized_url_for_log(&url),
        options.model,
        wav.len(),
        options.translate_to_english
    );

    let file_part = Part::bytes(wav)
        .file_name("audio.wav")
        .mime_str("audio/wav")
        .map_err(|e| AttemptError::permanent(format!("Failed to set MIME: {e}")))?;

    let mut form = Form::new()
        .text("model", options.model.clone())
        .text("response_format", "json")
        .part("file", file_part);

    if let Some(language) = form_language(options.language.as_deref()) {
        form = form.text("language", language);
    }

    if !options.custom_words.is_empty() {
        form = form.text("prompt", options.custom_words.join(", "));
    }

    let client = build_client(api_key, timeout).map_err(AttemptError::permanent)?;
    let response = match client.post(&url).multipart(form).send().await {
        Ok(response) => response,
        Err(e) => {
            let message = format!("Remote STT request failed: {e}");
            return Err(if retryable_request_error(&e) {
                AttemptError::transient(message)
            } else {
                AttemptError::permanent(message)
            });
        }
    };

    let status = response.status();
    if !status.is_success() {
        let body = response
            .text()
            .await
            .unwrap_or_else(|_| "<failed to read body>".to_string());
        warn!("Remote STT non-success {status}: {body}");
        let message = format!("Remote STT HTTP {status}: {body}");
        return Err(if retryable_status(status) {
            AttemptError::transient(message)
        } else {
            AttemptError::permanent(message)
        });
    }

    // The voice-cpu service reports the detected or forced language in this
    // header. A third-party server may omit it; then the caller keeps its
    // requested-language decision.
    let language = response
        .headers()
        .get("x-stt-language")
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| {
            !value.is_empty()
                && !value.eq_ignore_ascii_case("unknown")
                && !value.eq_ignore_ascii_case("auto")
        })
        .map(|value| {
            let lower = value.to_ascii_lowercase();
            crate::managers::model::canonical_language_code(&lower).to_string()
        })
        .filter(|value| crate::catalog::offers_language(value));

    match response.json::<TranscriptionResponse>().await {
        Ok(parsed) => Ok(RemoteTranscription {
            text: parsed.text,
            language,
        }),
        Err(e) => {
            let message = format!("Failed to parse remote STT response: {e}");
            if retryable_request_error(&e) {
                Err(AttemptError::transient(message))
            } else {
                Err(AttemptError::permanent(message))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provider(base_url: &str) -> TranscriptionProvider {
        TranscriptionProvider {
            id: "test".to_string(),
            label: "Test".to_string(),
            base_url: base_url.to_string(),
            allow_base_url_edit: true,
            health_endpoint: None,
        }
    }

    fn opts(translate: bool) -> RemoteTranscribeOptions {
        RemoteTranscribeOptions {
            model: "whisper-1".to_string(),
            language: None,
            custom_words: vec![],
            translate_to_english: translate,
        }
    }

    #[test]
    fn url_helpers_trim_trailing_slash() {
        let p = provider("http://example.com/v1/");
        assert_eq!(
            transcribe_url(&p, false),
            "http://example.com/v1/audio/transcriptions"
        );
        assert_eq!(
            transcribe_url(&p, true),
            "http://example.com/v1/audio/translations"
        );
        assert_eq!(health_url(&p), "http://example.com/v1/models");
    }

    #[test]
    fn health_url_respects_custom_endpoint() {
        let mut p = provider("http://example.com/v1");
        p.health_endpoint = Some("/health".to_string());
        assert_eq!(health_url(&p), "http://example.com/v1/health");
    }

    #[test]
    fn build_headers_sets_bearer_when_key_present() {
        let headers = build_headers("secret").unwrap();
        assert_eq!(
            headers.get(AUTHORIZATION).unwrap().to_str().unwrap(),
            "Bearer secret"
        );
    }

    #[test]
    fn build_headers_omits_auth_when_key_empty() {
        let headers = build_headers("").unwrap();
        assert!(headers.get(AUTHORIZATION).is_none());
    }

    #[tokio::test]
    async fn health_check_returns_ok_on_200() {
        let mut server = mockito::Server::new_async().await;
        let _m = server
            .mock("GET", "/models")
            .with_status(200)
            .with_body(r#"{"data":[]}"#)
            .create_async()
            .await;
        let p = provider(&server.url());
        health_check(&p, "k").await.expect("expected Ok");
    }

    #[tokio::test]
    async fn health_check_errors_on_5xx() {
        let mut server = mockito::Server::new_async().await;
        let _m = server
            .mock("GET", "/models")
            .with_status(503)
            .create_async()
            .await;
        let p = provider(&server.url());
        assert!(health_check(&p, "k").await.is_err());
    }

    #[tokio::test]
    async fn health_check_errors_on_empty_base_url() {
        let p = provider("");
        assert!(health_check(&p, "k").await.is_err());
    }

    #[tokio::test]
    async fn transcribe_happy_path_returns_text() {
        let mut server = mockito::Server::new_async().await;
        let m = server
            .mock("POST", "/audio/transcriptions")
            .match_header("authorization", "Bearer test-key")
            .with_status(200)
            .with_header("content-type", "application/json")
            .with_body(r#"{"text":"hello world"}"#)
            .create_async()
            .await;
        let p = provider(&server.url());
        let audio = vec![0.1f32; 1600]; // 100ms of silence-ish
        let result = transcribe(&p, "test-key", &audio, &opts(false))
            .await
            .unwrap();
        assert_eq!(result.text, "hello world");
        assert_eq!(result.language, None);
        m.assert_async().await;
    }

    #[tokio::test]
    async fn transcribe_reads_language_header() {
        let mut server = mockito::Server::new_async().await;
        let m = server
            .mock("POST", "/audio/transcriptions")
            .with_status(200)
            .with_header("content-type", "application/json")
            .with_header("x-stt-language", "en")
            .with_body(r#"{"text":"hello world"}"#)
            .create_async()
            .await;
        let p = provider(&server.url());
        let result = transcribe(&p, "k", &[0.0; 1600], &opts(false))
            .await
            .unwrap();
        assert_eq!(result.text, "hello world");
        assert_eq!(result.language.as_deref(), Some("en"));
        m.assert_async().await;
    }

    #[tokio::test]
    async fn transcribe_ignores_auto_and_unknown_language_headers() {
        for header in ["auto", "Unknown", "unknown", "zz"] {
            let mut server = mockito::Server::new_async().await;
            let m = server
                .mock("POST", "/audio/transcriptions")
                .with_status(200)
                .with_header("content-type", "application/json")
                .with_header("x-stt-language", header)
                .with_body(r#"{"text":"hello"}"#)
                .create_async()
                .await;
            let p = provider(&server.url());
            let result = transcribe(&p, "k", &[0.0; 1600], &opts(false))
                .await
                .unwrap();
            assert_eq!(result.language, None, "{header}");
            m.assert_async().await;
        }
    }

    #[tokio::test]
    async fn transcribe_preview_returns_text() {
        let mut server = mockito::Server::new_async().await;
        let m = server
            .mock("POST", "/audio/transcriptions")
            .with_status(200)
            .with_header("content-type", "application/json")
            .with_body(r#"{"text":"live preview"}"#)
            .create_async()
            .await;
        let p = provider(&server.url());
        let result = transcribe_preview(&p, "k", &[0.0; 1600], &opts(false))
            .await
            .unwrap();
        assert_eq!(result.text, "live preview");
        m.assert_async().await;
    }

    #[tokio::test]
    async fn transcribe_uses_translations_endpoint_when_translating() {
        let mut server = mockito::Server::new_async().await;
        let _m = server
            .mock("POST", "/audio/translations")
            .with_status(200)
            .with_body(r#"{"text":"translated"}"#)
            .create_async()
            .await;
        let p = provider(&server.url());
        let result = transcribe(&p, "k", &[0.0; 16], &opts(true)).await.unwrap();
        assert_eq!(result.text, "translated");
    }

    #[tokio::test]
    async fn transcribe_propagates_401_as_error() {
        let mut server = mockito::Server::new_async().await;
        let _m = server
            .mock("POST", "/audio/transcriptions")
            .with_status(401)
            .with_body(r#"{"error":"bad key"}"#)
            .create_async()
            .await;
        let p = provider(&server.url());
        let err = transcribe(&p, "k", &[0.0; 16], &opts(false))
            .await
            .unwrap_err();
        assert!(err.contains("401"));
    }

    #[tokio::test]
    async fn transcribe_errors_on_malformed_json() {
        let mut server = mockito::Server::new_async().await;
        let _m = server
            .mock("POST", "/audio/transcriptions")
            .with_status(200)
            .with_body("not json")
            .create_async()
            .await;
        let p = provider(&server.url());
        assert!(transcribe(&p, "k", &[0.0; 16], &opts(false)).await.is_err());
    }

    #[tokio::test]
    async fn transcribe_errors_on_empty_model() {
        let server = mockito::Server::new_async().await;
        let p = provider(&server.url());
        let mut o = opts(false);
        o.model = String::new();
        assert!(transcribe(&p, "k", &[0.0; 16], &o).await.is_err());
    }

    #[test]
    fn form_language_omits_auto_and_empty() {
        assert_eq!(form_language(None), None);
        assert_eq!(form_language(Some("")), None);
        assert_eq!(form_language(Some("auto")), None);
        assert_eq!(form_language(Some(" Auto ")), None);
        assert_eq!(form_language(Some(" en ")), Some("en".to_string()));
    }

    #[test]
    fn form_language_normalizes_script_tags() {
        assert_eq!(form_language(Some("en")), Some("en".to_string()));
        assert_eq!(form_language(Some("he")), Some("he".to_string()));
        assert_eq!(form_language(Some("zh-Hans")), Some("zh".to_string()));
    }

    #[tokio::test]
    async fn transcribe_sends_the_explicit_language_field() {
        let mut server = mockito::Server::new_async().await;
        let m = server
            .mock("POST", "/audio/transcriptions")
            .match_request(|req| {
                let body = req
                    .body()
                    .map(|b| String::from_utf8_lossy(b))
                    .unwrap_or_default();
                body.contains("name=\"language\"") && body.contains("\r\n\r\nhe\r\n")
            })
            .with_status(200)
            .with_body(r#"{"text":"hello"}"#)
            .create_async()
            .await;
        let p = provider(&server.url());
        let mut o = opts(false);
        o.language = Some("he".to_string());
        transcribe(&p, "k", &[0.0; 1600], &o).await.unwrap();
        m.assert_async().await;
    }

    #[tokio::test]
    async fn transcribe_omits_the_language_field_for_auto() {
        let mut server = mockito::Server::new_async().await;
        let m = server
            .mock("POST", "/audio/transcriptions")
            .match_request(|req| {
                let body = req
                    .body()
                    .map(|b| String::from_utf8_lossy(b))
                    .unwrap_or_default();
                !body.contains("name=\"language\"")
            })
            .with_status(200)
            .with_body(r#"{"text":"hello"}"#)
            .create_async()
            .await;
        let p = provider(&server.url());
        transcribe(&p, "k", &[0.0; 1600], &opts(false))
            .await
            .unwrap();
        m.assert_async().await;
    }

    #[test]
    fn retryable_status_accepts_server_errors_only() {
        assert!(retryable_status(reqwest::StatusCode::INTERNAL_SERVER_ERROR));
        assert!(retryable_status(reqwest::StatusCode::SERVICE_UNAVAILABLE));
        assert!(retryable_status(reqwest::StatusCode::REQUEST_TIMEOUT));
        assert!(!retryable_status(reqwest::StatusCode::BAD_REQUEST));
        assert!(!retryable_status(reqwest::StatusCode::UNAUTHORIZED));
        assert!(!retryable_status(reqwest::StatusCode::NOT_FOUND));
        assert!(!retryable_status(reqwest::StatusCode::PAYLOAD_TOO_LARGE));
        assert!(!retryable_status(reqwest::StatusCode::TOO_MANY_REQUESTS));
    }

    #[tokio::test]
    async fn transcribe_retries_server_errors() {
        let mut server = mockito::Server::new_async().await;
        let m = server
            .mock("POST", "/audio/transcriptions")
            .with_status(503)
            .with_body("backend unavailable")
            .expect(TRANSCRIBE_MAX_ATTEMPTS)
            .create_async()
            .await;
        let p = provider(&server.url());
        let err = transcribe(&p, "k", &[0.0; 16], &opts(false))
            .await
            .unwrap_err();
        assert!(err.contains("503"));
        m.assert_async().await;
    }

    #[tokio::test]
    async fn transcribe_does_not_retry_client_errors() {
        let mut server = mockito::Server::new_async().await;
        let m = server
            .mock("POST", "/audio/transcriptions")
            .with_status(400)
            .with_body(r#"{"error":"bad request"}"#)
            .expect(1)
            .create_async()
            .await;
        let p = provider(&server.url());
        let err = transcribe(&p, "k", &[0.0; 16], &opts(false))
            .await
            .unwrap_err();
        assert!(err.contains("400"));
        m.assert_async().await;
    }
}
