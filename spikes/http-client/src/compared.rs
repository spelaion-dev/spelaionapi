//! What the proposal is compared with: hyper-util's pooled client, and reqwest.
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use anyhow::Result;
use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::Request;
use hyper_util::client::legacy::{Client, connect::HttpConnector};
use hyper_util::rt::TokioExecutor;
use spelaion_transport::{Route, Target};
use tokio::net::TcpListener;

use crate::client::chain;
use crate::{ms, seen, servers};

fn pooled(retry: bool, http2: bool) -> Client<HttpConnector, Full<Bytes>> {
    Client::builder(TokioExecutor::new())
        .retry_canceled_requests(retry)
        .http2_only(http2)
        .build_http()
}

fn plain(retry: bool, http2: bool) -> Result<reqwest::Client> {
    let mut builder = reqwest::Client::builder()
        .no_proxy()
        .tls_backend_preconfigured((*servers::tls(true, false, &[])?).clone());
    if !retry {
        builder = builder.retry(reqwest::retry::never());
    }
    if http2 {
        builder = builder.http2_prior_knowledge();
    }
    Ok(builder.build()?)
}

pub async fn two_sends(run: u32) -> Result<()> {
    for retry in [true, false] {
        let id = format!("pool-{retry}-{run}");
        let address = format!("http://127.0.0.1:{}/cut/reused?id={id}", servers::HTTP);
        let client = pooled(retry, false);
        client
            .get(address.parse()?)
            .await?
            .into_body()
            .collect()
            .await?;
        let post = Request::post(&address).body(Full::from("x"))?;
        let second = match client.request(post).await {
            Ok(answer) => format!("answered: {}", answer.status()),
            Err(error) => format!("failed: {}", chain(&error)),
        };
        let name = if retry {
            "as it comes"
        } else {
            "its retry off"
        };
        println!(
            "| hyper-util's pool, {name} | {second} | {} |",
            seen(&id).await?
        );
    }
    for retry in [true, false] {
        let id = format!("reqwest-{retry}-{run}");
        let address = format!("http://127.0.0.1:{}/cut/reused?id={id}", servers::HTTP);
        let client = plain(retry, false)?;
        client.get(&address).send().await?.bytes().await?;
        let second = match client.post(&address).body("x").send().await {
            Ok(answer) => format!("answered: {}", answer.status()),
            Err(error) => format!("failed: {}", chain(&error.without_url())),
        };
        let name = if retry {
            "as it comes"
        } else {
            "`retry::never()`"
        };
        println!("| reqwest, {name} | {second} | {} |", seen(&id).await?);
    }
    Ok(())
}

pub async fn refused(port: u16, arrived: &AtomicUsize) -> Result<()> {
    let address = format!("http://127.0.0.1:{port}/");
    for retry in [true, false] {
        let _ = pooled(retry, true).get(address.parse()?).await;
        let name = if retry {
            "as it comes"
        } else {
            "its retry off"
        };
        println!(
            "| hyper-util's pool, {name} | {} |",
            arrived.swap(0, Ordering::SeqCst)
        );
    }
    for retry in [true, false] {
        let _ = plain(retry, true)?.post(&address).body("x").send().await;
        let name = if retry {
            "as it comes"
        } else {
            "`retry::never()`"
        };
        println!(
            "| reqwest, {name} | {} |",
            arrived.swap(0, Ordering::SeqCst)
        );
    }
    Ok(())
}

/// Times how long reqwest's connector takes: the only place it lets us in.
#[derive(Clone, Default)]
struct Timer(Arc<Mutex<Option<Duration>>>);

#[derive(Clone)]
struct TimedConnector<S> {
    inner: S,
    timer: Timer,
}

impl<S> tower::Layer<S> for Timer {
    type Service = TimedConnector<S>;
    fn layer(&self, inner: S) -> Self::Service {
        TimedConnector {
            inner,
            timer: self.clone(),
        }
    }
}

impl<S, R> tower::Service<R> for TimedConnector<S>
where
    S: tower::Service<R>,
    S::Future: Send + 'static,
{
    type Response = S::Response;
    type Error = S::Error;
    type Future = std::pin::Pin<Box<dyn Future<Output = Result<S::Response, S::Error>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, request: R) -> Self::Future {
        let started = Instant::now();
        let connecting = self.inner.call(request);
        let timer = self.timer.clone();
        Box::pin(async move {
            let done = connecting.await;
            *timer.0.lock().expect("not poisoned") = Some(started.elapsed());
            done
        })
    }
}

/// A port of this machine whose every connection goes to `target` by the route.
async fn local_port(route: Arc<Route>, target: Target) -> Result<SocketAddr> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let (route, target) = (route.clone(), target.clone());
            tokio::spawn(async move {
                // An error of the route stays here: the client only sees its socket close.
                if let Ok(mut stream) = route.stream(&target).await {
                    let _ = tokio::io::copy_bidirectional(&mut socket, &mut stream).await;
                }
            });
        }
    });
    Ok(address)
}

pub async fn reqwest_through_a_local_port() -> Result<()> {
    let route = Arc::new(servers::route().await?);
    let config = (*servers::tls(true, false, &["h2", "http/1.1"])?).clone();
    for host in ["inside", "nowhere"] {
        let target = Target {
            host: host.into(),
            port: 443,
        };
        let address = local_port(route.clone(), target.clone()).await?;
        let timer = Timer::default();
        let client = reqwest::Client::builder()
            .no_proxy()
            .retry(reqwest::retry::never())
            .tls_backend_preconfigured(config.clone())
            .resolve(host, address)
            .connector_layer(timer.clone())
            .build()?;
        let started = Instant::now();
        let sent = client.get(format!("https://{host}/echo")).send().await;
        let head = started.elapsed();
        let connecting = timer.0.lock().expect("not poisoned").map_or("–".into(), ms);
        match sent {
            Ok(answer) => println!(
                "`{host}`: {} {:?}; TCP and TLS together {connecting} ms, of {} ms until the answer",
                answer.status(),
                answer.version(),
                ms(head),
            ),
            Err(error) => println!("`{host}`, by reqwest: {}", chain(&error)),
        }
        if let Err(error) = route.stream(&target).await {
            println!("`{host}`, by the route itself: {error}");
        }
    }
    Ok(())
}
