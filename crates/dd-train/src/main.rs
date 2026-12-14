//! `dd-train`: training binary (not shipped). See `docs/design/dd-brain.md`.
//!
//! ```text
//! dd-train validate --before FILE --after FILE [--seeds N] [--json]   (offline sim check)
//! dd-train planner-ab [--seeds N] [--samples N] [--json] [--out FILE] (synthetic town A/B)
//! dd-train <train|bc|ppo|eval> [options]
//!   --out DIR            run directory (default runs/default)
//!   --resume             continue from DIR/latest.ddck
//!   --seed N             run seed (default 1)
//!   --threads N          worker threads (default: all cores)
//!   --nice               lower process priority (Linux nice 10 / Windows below normal)
//!   --pause-when-active  pause between iterations while the user is active (stub monitor)
//!   --envs N             parallel envs (default 64)
//!   --steps N            steps per env per iteration (default 64)
//!   --iters N            PPO iterations (default 200)
//!   --bc-rounds N        BC/DAgger rounds before PPO (default 5)
//!   --hidden N           hidden units (default 128)
//!   --eval-every N       evaluate vs the rule Brain every N PPO iterations (default 10)
//!   --eval-episodes N    episodes per env in evaluation (default 2)
//! ```
//! Content: the synthetic dd-sim set only (v0); real-install scenarios come later.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use dd_brain::OBS_DIM;
use dd_brain::model::NetConfig;
use dd_sim::{NUM_ACTIONS, compile, synthetic};
use dd_train::checkpoint;
use dd_train::system::{
    ActivityMonitor, NeverActive, init_threads, lower_priority, wait_while_active,
};
use dd_train::{Agent, BcConfig, Dataset, PpoConfig, SimVecEnv, Trainer, dagger_round, evaluate};

#[derive(Debug)]
struct Args {
    cmd: String,
    out: PathBuf,
    resume: bool,
    seed: u64,
    threads: Option<usize>,
    nice: bool,
    pause_when_active: bool,
    envs: usize,
    steps: usize,
    iters: u64,
    bc_rounds: u64,
    hidden: usize,
    eval_every: u64,
    eval_episodes: u32,
}

fn usage() -> ! {
    eprintln!(
        "usage: dd-train <train|bc|ppo|eval> [--out DIR] [--resume] [--seed N] [--threads N] \
         [--nice] [--pause-when-active] [--envs N] [--steps N] [--iters N] [--bc-rounds N] \
         [--hidden N] [--eval-every N] [--eval-episodes N]"
    );
    std::process::exit(2)
}

fn parse() -> Args {
    if std::env::args().nth(1).as_deref() == Some("validate") {
        let rest: Vec<String> = std::env::args().skip(2).collect();
        std::process::exit(dd_train::validate::run_cli(&rest));
    }
    if std::env::args().nth(1).as_deref() == Some("planner-ab") {
        let rest: Vec<String> = std::env::args().skip(2).collect();
        std::process::exit(dd_train::planner_ab::run_cli(&rest));
    }
    let mut it = std::env::args().skip(1);
    let cmd = it.next().unwrap_or_else(|| usage());
    if !matches!(cmd.as_str(), "train" | "bc" | "ppo" | "eval") {
        usage();
    }
    let mut a = Args {
        cmd,
        out: PathBuf::from("runs/default"),
        resume: false,
        seed: 1,
        threads: None,
        nice: false,
        pause_when_active: false,
        envs: 64,
        steps: 64,
        iters: 200,
        bc_rounds: 5,
        hidden: 128,
        eval_every: 10,
        eval_episodes: 2,
    };
    fn num<T: std::str::FromStr>(v: Option<String>) -> T {
        v.and_then(|s| s.parse().ok()).unwrap_or_else(|| usage())
    }
    while let Some(flag) = it.next() {
        match flag.as_str() {
            "--out" => a.out = PathBuf::from(it.next().unwrap_or_else(|| usage())),
            "--resume" => a.resume = true,
            "--seed" => a.seed = num(it.next()),
            "--threads" => a.threads = Some(num(it.next())),
            "--nice" => a.nice = true,
            "--pause-when-active" => a.pause_when_active = true,
            "--envs" => a.envs = num(it.next()),
            "--steps" => a.steps = num(it.next()),
            "--iters" => a.iters = num(it.next()),
            "--bc-rounds" => a.bc_rounds = num(it.next()),
            "--hidden" => a.hidden = num(it.next()),
            "--eval-every" => a.eval_every = num(it.next()),
            "--eval-episodes" => a.eval_episodes = num(it.next()),
            _ => usage(),
        }
    }
    a
}

fn sim_env(seed: u64, n: usize) -> Result<SimVecEnv, String> {
    let c = synthetic::content();
    let sc = synthetic::scenarios()
        .iter()
        .map(|s| compile(&c, s, true).map_err(|e| e.to_string()))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(SimVecEnv::new(Arc::new(c), Arc::new(sc), seed, n))
}

fn log_line(out: &std::path::Path, line: &str) {
    println!("{line}");
    let path = out.join("log.txt");
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(f, "{line}");
    }
}

fn eval_vs_rule(t: &Trainer, a: &Args) -> Result<String, String> {
    let seed = a.seed ^ 0xE7A1;
    let policy = t.policy();
    let mut env = sim_env(seed, a.envs)?;
    let net = evaluate(
        &mut env,
        Agent::Net(&policy, &t.plain),
        a.eval_episodes,
        100_000,
    )?;
    let mut env = sim_env(seed, a.envs)?;
    let rule = evaluate(&mut env, Agent::Teacher, a.eval_episodes, 100_000)?;
    Ok(format!(
        "eval episodes={} model_win={:.3} model_return={:.3} rule_win={:.3} rule_return={:.3}",
        net.episodes,
        net.win_rate(),
        net.mean_return,
        rule.win_rate(),
        rule.mean_return
    ))
}

fn run(a: Args) -> Result<(), String> {
    if a.nice {
        lower_priority().map_err(|e| format!("--nice: {e}"))?;
    }
    if let Some(n) = a.threads {
        init_threads(n)?;
    }
    std::fs::create_dir_all(&a.out).map_err(|e| e.to_string())?;
    let monitor: Box<dyn ActivityMonitor> = Box::new(NeverActive);
    let net_cfg = NetConfig {
        obs_dim: OBS_DIM,
        hidden: a.hidden,
        actions: NUM_ACTIONS,
    };
    let ppo = PpoConfig {
        steps: a.steps,
        total_iters: a.iters,
        ..PpoConfig::default()
    };
    let latest = a.out.join("latest.ddck");
    let ck = if a.resume || a.cmd == "eval" {
        Some(checkpoint::load(&latest)?)
    } else {
        None
    };
    // A checkpoint fixes the network shape (`--hidden` is ignored then).
    let net_cfg = match &ck {
        Some(ck) => ck.net_config()?,
        None => net_cfg,
    };
    let mut t = Trainer::new(net_cfg, ppo, a.seed);
    if let Some(ck) = &ck {
        ck.restore(&mut t)?;
        log_line(
            &a.out,
            &format!("resumed iteration={} bc_round={}", t.iteration, t.bc_round),
        );
    }
    if a.cmd == "eval" {
        log_line(&a.out, &eval_vs_rule(&t, &a)?);
        return Ok(());
    }
    // Env seeds depend on the resume point, so a resumed run continues with
    // fresh episodes (not bit-identical to an uninterrupted run).
    let env_seed = a.seed ^ (t.iteration << 20) ^ (t.bc_round << 40);
    let mut env = sim_env(env_seed, a.envs)?;
    let save = |t: &Trainer, stage: &str| -> Result<(), String> {
        let mut extra = BTreeMap::new();
        extra.insert("stage".to_string(), stage.to_string());
        checkpoint::save(&latest, t, &extra)
    };
    let pause = |m: &dyn ActivityMonitor| {
        if a.pause_when_active {
            wait_while_active(m, Duration::from_secs(5));
        }
    };

    if a.cmd == "train" || a.cmd == "bc" {
        let cfg = BcConfig {
            rounds: a.bc_rounds,
            steps: a.steps,
            ..BcConfig::default()
        };
        let mut data = Dataset::default();
        while t.bc_round < cfg.rounds {
            pause(&*monitor);
            let r = dagger_round(&mut t, &mut env, &mut data, &cfg)?;
            log_line(
                &a.out,
                &format!(
                    "bc round={} beta={:.3} samples={} loss_first={:.4} loss_last={:.4} agree={:.3}",
                    r.round, r.beta, r.samples, r.first_loss, r.last_loss, r.agreement
                ),
            );
            save(&t, "bc")?;
        }
        log_line(&a.out, &eval_vs_rule(&t, &a)?);
    }
    if a.cmd == "train" || a.cmd == "ppo" {
        // A fresh optimizer for PPO (BC used a different learning rate).
        if t.iteration == 0 {
            t.optim = Trainer::make_optim(&t.cfg);
        }
        while t.iteration < a.iters {
            pause(&*monitor);
            let r = t.collect(&mut env)?;
            let s = t.update(&r);
            log_line(
                &a.out,
                &format!(
                    "ppo it={} episodes={} wins={} pg={:.4} v={:.4} ent={:.4} ks={:.4}x{:.3} kl={:.4} lr={:.2e}",
                    t.iteration,
                    r.episodes,
                    r.wins,
                    s.pg_loss,
                    s.v_loss,
                    s.entropy,
                    s.ks_loss,
                    s.ks_coef,
                    s.approx_kl,
                    s.lr
                ),
            );
            save(&t, "ppo")?;
            if a.eval_every > 0 && t.iteration.is_multiple_of(a.eval_every) {
                log_line(&a.out, &eval_vs_rule(&t, &a)?);
            }
        }
    }
    Ok(())
}

fn main() {
    if let Err(e) = run(parse()) {
        eprintln!("dd-train: {e}");
        std::process::exit(1);
    }
}
