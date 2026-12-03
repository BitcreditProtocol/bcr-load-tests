// standard library
use std::time::Instant;
// external crates
use relay_harness::error::Result;
use relay_harness::metrics::Timings;
use relay_harness::{check, client, config, listen, publish, record, report};
// local imports

// end imports

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a live relay; run with --ignored"]
async fn smoke() -> Result<()> {
    let cfg = config::from_env("smoke")?;
    let n = cfg.n_clients;
    let total_dms = n * cfg.dms_per_client;
    let total_events = n * cfg.events_per_client;
    let settings = format!(
        "clients {n}  ·  DMs each {}  ·  events each {}",
        cfg.dms_per_client, cfg.events_per_client
    );
    report::header("smoke", &cfg, &settings);
    let started = Instant::now();
    let mut failures = Vec::new();
    let mut timings = Timings::default();
    report::section("connect");
    let t = Instant::now();
    let clients =
        client::create_clients(&cfg.relay_url, n, cfg.connect_at_once, &mut timings).await?;
    report::step(true, "clients", &format!("{n} created"), t.elapsed());
    for (c, npub) in clients.iter().zip(client::npubs(&clients)) {
        report::note(&format!("{}  {npub}", c.name));
    }
    let t = Instant::now();
    let listeners = listen::start(&clients, &cfg.run_id, 0, false).await?;
    report::step(
        true,
        "listening",
        &format!("{n} clients subscribed"),
        t.elapsed(),
    );
    report::section("write");
    let t = Instant::now();
    let before = failures.len();
    publish::publish_relay_lists(&clients, &cfg.relay_list_url, &mut timings, &mut failures).await;
    let ok = failures.len() == before;
    report::step(ok, "relay lists", &format!("{n} sent"), t.elapsed());
    let t = Instant::now();
    let before = failures.len();
    publish::send_dms(
        &clients,
        &listeners,
        &cfg.relay_url,
        cfg.dms_per_client,
        &mut timings,
        &mut failures,
    )
    .await?;
    let ok = failures.len() == before;
    report::step(
        ok,
        "DMs",
        &format!("{total_dms} chain invites sent"),
        t.elapsed(),
    );
    let t = Instant::now();
    let before = failures.len();
    publish::publish_events(
        &clients,
        &listeners,
        &cfg.relay_url,
        &cfg.run_id,
        cfg.events_per_client,
        &mut timings,
        &mut failures,
    )
    .await?;
    let ok = failures.len() == before;
    report::step(
        ok,
        "events",
        &format!("{total_events} public events sent"),
        t.elapsed(),
    );
    report::section("read back");
    let t = Instant::now();
    let before = failures.len();
    let found = check::check_relay_lists(&clients, &mut timings, &mut failures).await;
    let ok = failures.len() == before;
    report::step(
        ok,
        "relay lists",
        &format!("{found}/{n} found"),
        t.elapsed(),
    );
    let t = Instant::now();
    let before = failures.len();
    let found = check::check_events(
        &clients,
        &cfg.run_id,
        total_events,
        &mut timings,
        &mut failures,
    )
    .await;
    let ok = failures.len() == before;
    report::step(
        ok,
        "events",
        &format!("{found}/{total_events} found"),
        t.elapsed(),
    );
    let t = Instant::now();
    let before = failures.len();
    let received =
        check::check_dms(&clients, cfg.dms_per_client, &mut timings, &mut failures).await;
    let ok = failures.len() == before;
    report::step(
        ok,
        "DMs",
        &format!("{received}/{n} clients got their DMs"),
        t.elapsed(),
    );
    let summaries = timings.summaries();
    report::metrics(&summaries);
    let settings = serde_json::json!({
        "clients": n,
        "dms_per_client": cfg.dms_per_client,
        "events_per_client": cfg.events_per_client,
    });
    let path = record::write(
        &cfg,
        "smoke",
        settings,
        &summaries,
        serde_json::Value::Null,
        &failures,
    )?;
    report::section("record");
    report::note(&path.display().to_string());
    report::summary(&failures, started.elapsed());
    assert!(
        failures.is_empty(),
        "{} problems, listed above",
        failures.len()
    );
    Ok(())
}
