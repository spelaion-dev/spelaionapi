//! API-2: can hyper send over the family's SSH route and time each part, and could reqwest?
//! Throwaway: see README.md. `cargo run --release`, or with the names of the parts to run.
mod client;
mod compared;
mod servers;

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use anyhow::{Result, bail, ensure};
use bytes::Bytes;
use client::{Answer, NotAnswered, Timings, open};
use servers::{HTTP, HTTPS, MUTUAL, SILENT, tls};

const ALL: [&str; 10] = [
    "phases", "slow", "upload", "speed", "names", "once", "headers", "trust", "cancel", "reqwest",
];

#[tokio::main]
async fn main() -> Result<()> {
    let mut parts: Vec<String> = std::env::args().skip(1).collect();
    if parts.is_empty() {
        parts = ALL.map(String::from).to_vec();
    }
    for part in parts {
        println!("\n## {part}\n");
        match part.as_str() {
            "phases" => phases().await?,
            "slow" => slow().await?,
            "upload" => upload().await?,
            "speed" => speed().await?,
            "names" => names().await?,
            "once" => once().await?,
            "headers" => headers().await?,
            "trust" => trust().await?,
            "cancel" => cancel().await?,
            "reqwest" => compared::reqwest_through_a_local_port().await?,
            other => bail!("there is no `{other}`"),
        }
    }
    Ok(())
}

const RUNS: usize = 20;

struct Case {
    name: &'static str,
    route: bool,
    tls: bool,
    protocols: &'static [&'static str],
    expected: &'static str,
}

impl Case {
    fn address(&self) -> (&'static str, u16) {
        match (self.route, self.tls) {
            (true, true) => ("inside", 443),
            (true, false) => ("inside", 80),
            (false, true) => ("127.0.0.1", HTTPS),
            (false, false) => ("127.0.0.1", HTTP),
        }
    }
}

const CASES: [Case; 6] = [
    Case {
        name: "direct, HTTP/1.1 in clear",
        route: false,
        tls: false,
        protocols: &[],
        expected: "HTTP/1.1",
    },
    Case {
        name: "direct, HTTPS, HTTP/1.1",
        route: false,
        tls: true,
        protocols: &["http/1.1"],
        expected: "HTTP/1.1",
    },
    Case {
        name: "direct, HTTPS, HTTP/2",
        route: false,
        tls: true,
        protocols: &["h2", "http/1.1"],
        expected: "HTTP/2.0",
    },
    Case {
        name: "two hops, HTTP/1.1 in clear",
        route: true,
        tls: false,
        protocols: &[],
        expected: "HTTP/1.1",
    },
    Case {
        name: "two hops, HTTPS, HTTP/1.1",
        route: true,
        tls: true,
        protocols: &["http/1.1"],
        expected: "HTTP/1.1",
    },
    Case {
        name: "two hops, HTTPS, HTTP/2",
        route: true,
        tls: true,
        protocols: &["h2", "http/1.1"],
        expected: "HTTP/2.0",
    },
];

/// One send by a connection of its own, by a route of its own.
async fn once_by(case: &Case, path: &str) -> Result<Answer> {
    let started = Instant::now();
    let route = if case.route {
        Some(servers::route().await?)
    } else {
        None
    };
    let route_took = route.as_ref().map(|_| started.elapsed());
    let (host, port) = case.address();
    let config = if case.tls {
        Some((host, tls(true, false, case.protocols)?))
    } else {
        None
    };
    let mut connection = open(route.as_ref(), host, port, config).await?;
    ensure!(
        connection.protocol() == case.expected,
        "it spoke {}",
        connection.protocol()
    );
    let mut answer = connection.get(host, path).await?;
    answer.timings.route = route_took;
    ensure!(answer.head.status() == 200, "{}", answer.head.status());
    Ok(answer)
}

fn ms(time: Duration) -> String {
    format!("{:.1}", time.as_secs_f64() * 1000.0)
}

fn median(answers: &[Timings], part: impl Fn(&Timings) -> Option<Duration>) -> String {
    let mut times: Vec<Duration> = answers.iter().filter_map(part).collect();
    times.sort();
    times
        .get(times.len() / 2)
        .map_or("–".into(), |time| ms(*time))
}

async fn phases() -> Result<()> {
    println!(
        "Medians of {RUNS} sends of `GET /echo`, each by a new connection and route, in ms:\n"
    );
    println!(
        "| | Route | DNS | TCP | TLS | Upload | Wait | Download |\n|---|---|---|---|---|---|---|---|"
    );
    for case in &CASES {
        once_by(case, "/echo").await?;
        let mut all = Vec::new();
        for _ in 0..RUNS {
            let answer = once_by(case, "/echo").await?;
            // The server's own word for what it was spoken to.
            let echoed: serde_json::Value = serde_json::from_slice(&answer.body)?;
            ensure!(echoed["protocol"] == case.expected, "{echoed}");
            all.push(answer.timings);
        }
        println!(
            "| {} | {} | {} | {} | {} | {} | {} | {} |",
            case.name,
            median(&all, |t| t.route),
            median(&all, |t| t.dns),
            median(&all, |t| t.tcp),
            median(&all, |t| t.tls),
            median(&all, |t| Some(t.upload)),
            median(&all, |t| Some(t.wait)),
            median(&all, |t| Some(t.download)),
        );
    }
    Ok(())
}

async fn slow() -> Result<()> {
    println!("A slow part is counted where it belongs:\n");
    println!("| | Wait | Download |\n|---|---|---|");
    for case in [&CASES[1], &CASES[2], &CASES[5]] {
        for path in ["/slow/headers?ms=500", "/slow/body?ms=100"] {
            let timings = once_by(case, path).await?.timings;
            println!(
                "| {}, `{path}` | {} | {} |",
                case.name,
                ms(timings.wait),
                ms(timings.download)
            );
        }
    }
    Ok(())
}

async fn upload() -> Result<()> {
    println!("`POST /echo` with 32 MiB, median of 3, in ms:\n");
    println!("| | Upload | Wait |\n|---|---|---|");
    for case in &CASES[1..] {
        let mut all = Vec::new();
        for _ in 0..3 {
            let route = if case.route {
                Some(servers::route().await?)
            } else {
                None
            };
            let (host, port) = case.address();
            let config = if case.tls {
                Some((host, tls(true, false, case.protocols)?))
            } else {
                None
            };
            let mut connection = open(route.as_ref(), host, port, config).await?;
            let body = Bytes::from(vec![7u8; 32 << 20]);
            match connection.send("POST", host, "/echo", &[], body).await? {
                Ok(answer) => {
                    let echoed: serde_json::Value = serde_json::from_slice(&answer.body)?;
                    ensure!(echoed["body_bytes"] == 32 << 20, "{echoed}");
                    all.push(answer.timings);
                }
                Err(_) => bail!("no answer"),
            }
        }
        println!(
            "| {} | {} | {} |",
            case.name,
            median(&all, |t| Some(t.upload)),
            median(&all, |t| Some(t.wait))
        );
    }
    Ok(())
}

async fn speed() -> Result<()> {
    println!("100 MiB (`/lines/104857600`), median of 3:\n");
    println!("| | MiB/s |\n|---|---|");
    for case in &CASES {
        let mut times = Vec::new();
        for _ in 0..3 {
            let answer = once_by(case, "/lines/104857600").await?;
            ensure!(
                answer.body.len() == 104_857_600,
                "{} bytes",
                answer.body.len()
            );
            times.push(answer.timings.download);
        }
        times.sort();
        println!("| {} | {:.0} |", case.name, 100.0 / times[1].as_secs_f64());
    }
    Ok(())
}

async fn names() -> Result<()> {
    println!(
        "A name with an address where nobody listens (`localhost`, IPv4 only), 5 connections:\n"
    );
    println!("| | TCP, ms |\n|---|---|");
    let (mut by_turns, mut in_order) = (Vec::new(), Vec::new());
    for _ in 0..5 {
        by_turns.push(
            open(None, "localhost", HTTP, None)
                .await?
                .opened
                .tcp
                .unwrap_or_default(),
        );
        let started = Instant::now();
        tokio::net::TcpStream::connect(("localhost", HTTP)).await?;
        in_order.push(started.elapsed());
    }
    by_turns.sort();
    in_order.sort();
    println!(
        "| Both families, 25 ms apart (250 ms when it is not this machine) | {} |",
        ms(by_turns[2])
    );
    println!("| One address after another | {} |", ms(in_order[2]));
    Ok(())
}

/// How many requests with this id reached the server.
pub async fn seen(id: &str) -> Result<String> {
    let mut connection = open(None, "127.0.0.1", HTTP, None).await?;
    let answer = connection.get("127.0.0.1", &format!("/seen/{id}")).await?;
    Ok(String::from_utf8_lossy(&answer.body).trim().to_string())
}

async fn once() -> Result<()> {
    println!(
        "Two sends to `/cut/reused`: the first is answered, the second arrives and its connection dies.\n"
    );
    println!("| Client | Second send | Arrived in all |\n|---|---|---|");
    let run = std::process::id();
    let id = format!("own-{run}");
    let path = format!("/cut/reused?id={id}");
    let mut connection = open(None, "127.0.0.1", HTTP, None).await?;
    connection.get("127.0.0.1", &path).await?;
    connection.ready().await?;
    let second = match connection
        .send("POST", "127.0.0.1", &path, &[], Bytes::from_static(b"x"))
        .await?
    {
        Ok(_) => "answered".into(),
        Err(NotAnswered::Unsent(why)) => format!("given back unsent: {why}"),
        Err(NotAnswered::Unknown(why)) => format!("failed: {why}"),
    };
    println!(
        "| hyper, one connection | {second} | {} |",
        seen(&id).await?
    );
    compared::two_sends(run).await?;

    println!("\nEvery HTTP/2 stream is reset with REFUSED_STREAM; one send:\n");
    println!("| Client | Arrived |\n|---|---|");
    let (port, arrived) = servers::refuses_every_stream().await?;
    let mut connection = client::open_http2_in_clear(port).await?;
    ensure!(
        connection.get("refuses", "/").await.is_err(),
        "it was answered"
    );
    println!(
        "| hyper, one connection | {} |",
        arrived.swap(0, Ordering::SeqCst)
    );
    compared::refused(port, &arrived).await?;

    race().await
}

/// The server closes an idle connection just as we send by it: what our side can know, and
/// whether it is true.
async fn race() -> Result<()> {
    const TRIES: usize = 4000;
    let idle = Duration::from_millis(30);
    let (port, arrived) = servers::closes_when_idle(idle).await?;
    let mut outcomes = [
        ("Closed, seen before sending", 0, 0),
        ("hyper gave the request back unsent", 0, 0),
        ("It failed after being written", 0, 0),
    ];
    for batch in 0..TRIES / 100 {
        let mut tasks = tokio::task::JoinSet::new();
        for n in 0..100 {
            tasks.spawn(async move {
                let path = format!("/second/{batch}/{n}");
                let mut connection = open(None, "127.0.0.1", port, None).await?;
                connection.get("127.0.0.1", "/first").await?;
                // Up to 20 ms around the moment the server closes. Spun, since Windows's timer
                // is coarser than the differences that matter here.
                let until = Instant::now() + idle - Duration::from_millis(5)
                    + Duration::from_micros(n * 200);
                while Instant::now() < until {
                    tokio::task::yield_now().await;
                }
                if connection.is_closed() {
                    return anyhow::Ok((0, path));
                }
                match connection
                    .send("GET", "127.0.0.1", &path, &[], Bytes::new())
                    .await?
                {
                    Ok(_) => bail!("the server never answers a second request"),
                    Err(NotAnswered::Unsent(_)) => Ok((1, path)),
                    Err(NotAnswered::Unknown(_)) => Ok((2, path)),
                }
            });
        }
        while let Some(done) = tasks.join_next().await {
            let (outcome, path) = done??;
            outcomes[outcome].1 += 1;
            outcomes[outcome].2 +=
                usize::from(arrived.lock().expect("not poisoned").contains(&path));
        }
    }
    println!("\n{TRIES} sends by a connection the server closes at about the same moment:\n");
    println!("| What our side knew | Times | Of them, the request had arrived |\n|---|---|---|");
    for (name, times, had_arrived) in outcomes {
        println!("| {name} | {times} | {had_arrived} |");
    }
    Ok(())
}

async fn headers() -> Result<()> {
    let sent = [
        ("X-Zeta", "1"),
        ("accept", "a/b"),
        ("X-Alpha", "2"),
        ("x-zeta", "3"),
    ];
    println!("Asked for, in this order: {sent:?}. By the wire:\n");
    let (port, head) = servers::raw().await?;
    let mut connection = open(None, "127.0.0.1", port, None).await?;
    let _ = connection
        .send(
            "PURGE",
            "example.test",
            "/a%2Fb?x=1&x&y=",
            &sent,
            Bytes::new(),
        )
        .await?;
    println!("```text\n{}\n```", head.await??.trim_end());
    Ok(())
}

async fn trust() -> Result<()> {
    println!("| | |\n|---|---|");
    let both: &[&str] = &["h2", "http/1.1"];
    let show = |name: &str, result: Result<Answer>| match result {
        Ok(answer) => println!(
            "| {name} | {} {:?} |",
            answer.head.status(),
            answer.head.version()
        ),
        Err(error) => println!("| {name} | {error:#} |"),
    };
    let ask = async |name: &str, port, own_ca, client| -> Result<Answer> {
        open(
            None,
            "127.0.0.1",
            port,
            Some((name, tls(own_ca, client, both)?)),
        )
        .await?
        .get(name, "/echo")
        .await
    };
    show(
        "Our CA, not told to trust it",
        ask("localhost", HTTPS, false, false).await,
    );
    show(
        "Our CA, trusted",
        ask("localhost", HTTPS, true, false).await,
    );
    show(
        "Another name than the certificate's",
        ask("wrong.test", HTTPS, true, false).await,
    );
    show(
        "Client certificate asked for, none given",
        ask("localhost", MUTUAL, true, false).await,
    );
    show(
        "Client certificate given",
        ask("localhost", MUTUAL, true, true).await,
    );
    // The system's own store still counts when a CA is added to it. The only address outside
    // this machine: nothing but the request goes there.
    let public = async {
        open(
            None,
            "example.com",
            443,
            Some(("example.com", tls(true, false, both)?)),
        )
        .await?
        .get("example.com", "/")
        .await
    };
    show("A public site, with our CA trusted too", public.await);
    for port in [HTTPS, MUTUAL] {
        let connection = open(
            None,
            "localhost",
            port,
            Some(("localhost", tls(true, true, both)?)),
        )
        .await?;
        println!(
            "| What TLS agreed on with port {port} | {} |",
            connection.agreed
        );
    }
    let silent = tokio::time::timeout(
        Duration::from_millis(500),
        ask("localhost", SILENT, true, false),
    )
    .await;
    println!(
        "| A server that never says anything, given up after 500 ms | {} |",
        if silent.is_err() {
            "stopped in TLS"
        } else {
            "it ended"
        }
    );
    Ok(())
}

async fn cancel() -> Result<()> {
    println!(
        "A send of `/slow/headers?ms=3000` dropped after 100 ms:\n\n| | The connection | A send after it |\n|---|---|---|"
    );
    for case in [&CASES[1], &CASES[2]] {
        let config = tls(true, false, case.protocols)?;
        let mut connection = open(None, "127.0.0.1", HTTPS, Some(("127.0.0.1", config))).await?;
        let sent = connection.get("127.0.0.1", "/slow/headers?ms=3000");
        ensure!(
            tokio::time::timeout(Duration::from_millis(100), sent)
                .await
                .is_err()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
        let state = if connection.is_closed() {
            "closed"
        } else {
            "open"
        };
        let started = Instant::now();
        let after = match connection.get("127.0.0.1", "/echo").await {
            Ok(answer) => format!("{} in {} ms", answer.head.status(), ms(started.elapsed())),
            Err(error) => format!("{error:#}"),
        };
        println!("| {} | {state} | {after} |", case.name);
    }
    Ok(())
}
