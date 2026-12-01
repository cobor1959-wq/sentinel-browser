use sentinel_agent_protocol::ModelRoute;
use std::{future::Future, time::Duration};

#[derive(Debug, Clone)]
pub struct HttpRequest {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub route: ModelRoute,
}

#[derive(Debug, thiserror::Error)]
pub enum TransportError {
    #[error("model provider could not be reached")]
    Unreachable,
    #[error("model provider returned status {0}")]
    Status(u16),
    #[error("model reply was too large")]
    TooLarge,
    #[error("request URL was refused")]
    BadUrl,
}

pub trait HttpTransport: Send + Sync {
    fn post_json(
        &self,
        request: HttpRequest,
    ) -> impl Future<Output = Result<Vec<u8>, TransportError>> + Send;
}

/// The real transport. Two separate clients so local and cloud traffic can
/// never share settings: the local one only talks to loopback, the cloud one
/// is https-only and vets every DNS answer against private, loopback,
/// link-local and metadata ranges (ADR-008). Neither follows redirects or
/// uses a system proxy.
pub struct ReqwestTransport {
    local: reqwest::Client,
    cloud: reqwest::Client,
}

impl ReqwestTransport {
    pub fn new() -> Result<Self, TransportError> {
        let base = || {
            reqwest::Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(Duration::from_secs(10))
                .timeout(Duration::from_secs(180))
        };
        Ok(Self {
            local: base().build().map_err(|_| TransportError::Unreachable)?,
            cloud: base()
                .https_only(true)
                .dns_resolver(sentinel_public_fetch::guard::public_resolver())
                .build()
                .map_err(|_| TransportError::Unreachable)?,
        })
    }
}

impl HttpTransport for ReqwestTransport {
    async fn post_json(&self, request: HttpRequest) -> Result<Vec<u8>, TransportError> {
        let client = match request.route {
            ModelRoute::Local => &self.local,
            ModelRoute::Cloud => &self.cloud,
        };
        let url = url::Url::parse(&request.url).map_err(|_| TransportError::BadUrl)?;
        let mut builder = client
            .post(url)
            .header("content-type", "application/json")
            .body(request.body);
        for (name, value) in &request.headers {
            builder = builder.header(name.as_str(), value.as_str());
        }
        let mut response = builder
            .send()
            .await
            .map_err(|_| TransportError::Unreachable)?;
        let status = response.status();
        let mut body = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| TransportError::Unreachable)?
        {
            if body.len() + chunk.len() > crate::MAX_RESPONSE_BYTES {
                return Err(TransportError::TooLarge);
            }
            body.extend_from_slice(&chunk);
        }
        if !status.is_success() {
            return Err(TransportError::Status(status.as_u16()));
        }
        Ok(body)
    }
}
