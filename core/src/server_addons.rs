//! The services of a server the app may use, all optional. Which provider is
//! chosen when the app is built, never in the app: without configuration it
//! is [`NoopServerAddonsProvider`], and nothing leaves the device.

use crate::{
    analytics::upload::{ToUpload, process_single_upload, upload_url},
    errors::AppError,
};
use async_trait::async_trait;
use std::sync::Arc;

/// The anonymous upload of the statistics of a match.
#[async_trait]
pub trait StatisticsUpload: Send + Sync {
    /// Sends the match; on an error it stays in the queue.
    async fn send(&self, m: ToUpload) -> Result<(), AppError>;
}

/// What a server offers: each service is `None` unless the provider has it,
/// and the app shows only what is there.
pub trait ServerAddonsProvider: Send + Sync {
    fn statistics_upload(&self) -> Option<&dyn StatisticsUpload> {
        None
    }
}

/// No server: the provider that offers nothing.
pub struct NoopServerAddonsProvider;

impl ServerAddonsProvider for NoopServerAddonsProvider {}

/// The client of the scout4all server, and an example for who writes their
/// own provider.
pub struct Scout4AllServerAddonsProvider {
    upload_url: String,
}

impl Scout4AllServerAddonsProvider {
    pub fn new(upload_url: impl Into<String>) -> Self {
        Self {
            upload_url: upload_url.into(),
        }
    }
}

#[async_trait]
impl StatisticsUpload for Scout4AllServerAddonsProvider {
    async fn send(&self, m: ToUpload) -> Result<(), AppError> {
        process_single_upload(m, &self.upload_url).await
    }
}

impl ServerAddonsProvider for Scout4AllServerAddonsProvider {
    fn statistics_upload(&self) -> Option<&dyn StatisticsUpload> {
        Some(self)
    }
}

/// An address of the server where nothing listens: the upload fails at once,
/// as without a network. For the tests (also of the apps: `for_tests`, and
/// the `ANALYTICS_UPLOAD_URL` of the Android tests in app/build.gradle.kts).
pub const NOWHERE: &str = "http://127.0.0.1:9/sign";

/// The provider this app was built with.
pub fn built_in() -> Arc<dyn ServerAddonsProvider> {
    match upload_url() {
        Some(url) => Arc::new(Scout4AllServerAddonsProvider::new(url)),
        None => Arc::new(NoopServerAddonsProvider),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_noop_provider_offers_nothing() {
        assert!(NoopServerAddonsProvider.statistics_upload().is_none());
        assert!(
            Scout4AllServerAddonsProvider::new(NOWHERE)
                .statistics_upload()
                .is_some()
        );
    }
}
