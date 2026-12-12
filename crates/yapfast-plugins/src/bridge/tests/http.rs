use super::*;
use crate::network::{ConnectPlan, Resolver, Served, Transport};
use futures_util::future::BoxFuture;
use futures_util::stream::{self, StreamExt};
use std::net::IpAddr;

/// A transport that answers 200 with one piece of body and no socket.
pub(super) struct Answered200;

impl Transport for Answered200 {
    fn send(&self, plan: ConnectPlan) -> BoxFuture<'static, Result<Served>> {
        Box::pin(async move {
            Ok(Served {
                status: 200,
                headers: Vec::new(),
                url: format!("https://{}{}", plan.host, plan.path),
                body: stream::once(async { Ok(b"hi".to_vec()) }).boxed(),
            })
        })
    }
}

/// A resolver that gives every name one public address.
pub(super) struct Anywhere;

impl Resolver for Anywhere {
    fn resolve(&self, _host: String, _port: u16) -> BoxFuture<'static, Result<Vec<IpAddr>>> {
        Box::pin(async move { Ok(vec![IpAddr::from([93, 184, 216, 34])]) })
    }
}

/// The gate the application installs, with the transport and resolver above,
/// and this plugin's manifest declared to it.
pub(super) fn install_gate(shared: &Shared, directory: &Path, plugin: &PluginId) -> Arc<Grants> {
    let grants = Arc::new(Grants::load(directory.join("grants.json")).expect("a grants file"));
    let gate = Arc::new(
        NetworkGate::new(
            Arc::clone(&grants),
            Arc::new(Answered200),
            directory.join("plugins-http"),
        )
        .with_resolver(Arc::new(Anywhere)),
    );
    *shared.gate.lock().unwrap_or_else(PoisonError::into_inner) = Some(gate);
    shared.declare(plugin);
    grants
}

/// One `http.fetch` call, as the helper hands one over.
pub(super) fn fetch_call(url: &str) -> HostCall {
    HostCall::new(call::method::HTTP_FETCH, HttpRequest::get(url)).expect("a call")
}
