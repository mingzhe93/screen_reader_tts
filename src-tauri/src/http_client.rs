//! The one place that starts an HTTP client for the internet or the local Assistant server.

/// `pocket-tts` enables reqwest's `default-tls` feature for the whole build, and reqwest then
/// prefers the operating system's TLS over rustls without saying so. Choose rustls here, so
/// every platform uses the same TLS library and the same bundled root certificates.
pub(crate) fn builder() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .use_rustls_tls()
        .user_agent(concat!("VoiceReader/", env!("CARGO_PKG_VERSION")))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    /// A client made with `Client::builder()` compiles and works, but silently uses another TLS
    /// library, so look for it in the source.
    #[test]
    fn app_code_builds_its_clients_here() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = 0;
        for entry in std::fs::read_dir(source).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().map_or(true, |ext| ext != "rs") || path.ends_with("http_client.rs") {
                continue;
            }
            files += 1;
            let text = std::fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
            let app_code = text.split("#[cfg(test)]\nmod tests").next().unwrap();
            assert!(!app_code.contains("Client::builder()"), "{} must use http_client::builder()", path.display());
        }
        assert!(files > 20, "source files were not found");
    }

    /// Needs internet: `cargo test --features build-base http_client:: -- --ignored`
    #[tokio::test]
    #[ignore = "needs network access"]
    async fn connects_securely_and_refuses_bad_certificates() {
        let client = super::builder().build().unwrap();
        for url in ["https://huggingface.co", "https://github.com", "https://html.duckduckgo.com/html/"] {
            client.get(url).send().await.unwrap_or_else(|error| panic!("{url}: {error:?}"));
        }
        for host in ["expired", "wrong.host", "self-signed", "untrusted-root"] {
            let error = client
                .get(format!("https://{host}.badssl.com/"))
                .send()
                .await
                .expect_err("a bad certificate must be refused");
            assert!(format!("{error:?}").contains("InvalidCertificate"), "{host}: {error:?}");
        }
    }
}
