use std::time::Duration;

use rustls::crypto::aws_lc_rs;
use ureq::{
    Agent, Body,
    http::Response,
    tls::{RootCerts, TlsConfig},
};

use crate::Error;

/// In bytes, for one download.
pub const LARGEST_DOWNLOAD: u64 = 1 << 28;

/// Gets files by their addresses. An error is only the reason, because an address can have a secret in it.
pub struct Web(Agent);

impl Web {
    pub fn new() -> Self {
        // Fails if one is chosen already, which serves as well.
        let _ = aws_lc_rs::default_provider().install_default();
        let tls = TlsConfig::builder()
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        let config = Agent::config_builder()
            .tls_config(tls)
            .http_status_as_error(false)
            .user_agent("neoc")
            .timeout_connect(Some(Duration::from_secs(30)))
            .timeout_recv_response(Some(Duration::from_secs(60)))
            .timeout_global(Some(Duration::from_secs(600)));
        Self(config.build().into())
    }

    /// `None` if nothing is there.
    pub fn download(&self, address: &str) -> Result<Option<Vec<u8>>, Error> {
        let Some(response) = self.get(address)? else {
            return Ok(None);
        };
        let mut body = response.into_body();
        let content = body.with_config().limit(LARGEST_DOWNLOAD).read_to_vec();
        content.map(Some).map_err(|error| error.to_string())
    }

    /// `None` if nothing is there.
    pub fn get(&self, address: &str) -> Result<Option<Response<Body>>, Error> {
        let response = self.0.get(address).call();
        let response = response.map_err(|error| error.to_string())?;
        match response.status().as_u16() {
            200 => Ok(Some(response)),
            404 => Ok(None),
            status => Err(format!("status {status}")),
        }
    }
}
