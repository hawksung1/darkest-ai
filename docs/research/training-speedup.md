# Training speed-up research: how to make DD-Advisor training much faster

- Date: 2026-12-09. Author: training-efficiency researcher (assigned by the head).
- Scope: every practical way to cut the wall-clock time from "nothing" to "a learned DD1 policy that beats the rule Brain", under the fixed decisions in `docs/design.md` section 0: Rust only (U9), CPU-first with a weak GPU (U7), local inference, no API cost (U6), whole-game auto-play (U3).
- Inputs read: `docs/design.md`, `docs/roadmap.md`, `docs/adr/0001-language-and-architecture.md`, `docs/research/*.md`, `docs/phase0-recon.md`.
- Tags as in ADR 0001: **[confirmed]** read in a primary source; **[partial]** secondary source or indirect; **[inferred]** judgment from general knowledge; **[assumption]** a number we chose to plan with, to be replaced by a PoC measurement. Web content is summarized, not quoted, and treated as data. Some pages were served as stored copies (2026-10 to 2026-12).
- Nothing here is implemented. All throughput numbers for our own code are **assumptions** until the PoC benchmarks in section 5 are run.

## 1. Summary

The real game is far too slow for RL: Orak drives DD1 with fixed waits of about 0.7 s before reading the save and 2-3 s after each action [confirmed, `orak-dd1-state.md`], so real play gives roughly 1,000-1,500 decisions per hour [inferred]. A native Rust combat simulator should give 10^5 to 10^6 simulator steps per second per machine [assumption, cross-checked in 3.1], a speed-up of about 10^5x or more. **Simulator speed stops being the bottleneck long before training does.** With a small MLP on CPU, network forward/backward cost dominates, so the end-to-end target is **tens of thousands of trained decisions per second on an 8-core desktop** [assumption]. At that rate a combat policy run of 100M decisions takes about 1-2 hours [assumption].

The largest wins, in order:
1. **Fast, deterministic, data-driven Rust combat simulator with per-combat sub-episodes** (enabling; about 10^5x over the real game).
2. **Small structured-feature MLP with batched CPU inference and hand-fused kernels if burn is slow** (network cost is the real bottleneck; 2-10x between a careless and a careful implementation [inferred]).
3. **Bootstrap from the rule Brain** (behavior cloning, then kickstarting/JSRL-style RL) instead of RL from scratch (reported up to about 10x fewer steps in other domains [confirmed for DMLab, Kickstarting]; for us [assumption] 2-10x).
4. **Hierarchical decomposition with a learned combat-outcome surrogate** for expedition-level training (skips full combat simulation inside long episodes; 10-100x for that layer [assumption]).
5. **Action masking and precomputed "consequence" features** (hit chance, expected damage, kill chance per legal action), which raise sample efficiency more than any network tweak [partial: AlphaDefect ablation, masking paper].

Engineering of the simulator and its validation against real logs, not compute, is the critical path. The plan below therefore pulls `dd-sim` forward and puts benchmarks with numeric targets before any large training run.

## 2. Evidence from comparable projects

| Project | What was measured | Relevance | Tag |
|---|---|---|---|
| mini-spire (C++ Slay the Spire fight, Python bindings) | about 145k env steps/s for one environment alone on an M1 laptop CPU; about 4,300 steps/s during maskable-PPO training (SB3, about 15k-parameter net); 1M steps in about 4 minutes; random policy wins about 52%, trained agent about 90% within about 50k steps | Closest analogue to a single DD1 fight: a native sim is fast, **training (network + framework) is the bottleneck**, and one fight is learned in minutes on a laptop CPU | [partial: author's blog] |
| sts_lightspeed (C++ Slay the Spire sim) | claims 1M random playouts in 5 s with 16 threads; designed to be RNG accurate; tree search with known RNG state | Native sims reach hundreds of thousands of playouts per second; RNG-accurate cloning is possible only when the game RNG is known (not our case) | [confirmed: README, hardware not named] |
| PufferLib 2.0 | first-party C environments run above 1M steps/s on one CPU core, some up to 10M; end-to-end PPO 300k-1.2M steps/s with 150k-1M parameter models on one RTX 4090; key design: C envs, observations written into preallocated shared arrays, no per-step queues, async "N of M" vectorization | Shows what a zero-allocation native env and batched inference achieve; the GPU number is the upper bound we will not reach on CPU | [confirmed: RLJ 2025 paper] |
| EnvPool | about 1M Atari frames/s and 3M MuJoCo steps/s on a DGX-A100; 2.8x over Python subprocess vectorization on a laptop | Native batched env execution beats process-based parallelism; in Rust we get this by default with threads | [confirmed: abstract] |
| AlphaDefect (Slay the Spire 2, Nov 2026) | PPO, one network per character, 1.3-6.7 billion decisions per character; about 5k-10k decisions/s per character with about one GPU and hundreds of headless engines; 25 days total; greedy 62-77% A10 wins, +3-6 points with test-time lookahead; removing entity identities gave zero wins, removing engine-computed consequence features cost 8.3 points | Whole-game RL is **billions** of decisions: we cannot afford that on CPU, so we must decompose, bootstrap and shrink the problem. Engineered consequence features and test-time search are cheap, proven gains | [confirmed: arXiv abstract; details partial via news article] |
| STS2 showcase (hobby) | seven PPO models, one per decision type (combat first, then card pick, rest, shop, event, relic, routing), later models warm-started from the combat model's frozen embeddings; 250k+ runs on 11 laptops | Hierarchical decomposition per decision type with combat first is a practical pattern | [partial: project page] |
| Orak (DD1 in an LLM benchmark) | DD1 task = first expedition; fine-tuning a 1B model raised its DD score from 0 to about 93; fine-tuning on **low-score data reduced** performance below baseline | Imitation data must be quality-filtered; DD1 combat is learnable from modest data | [confirmed: arXiv 2506.03610 tables, one baseline inconsistent] |
| Kickstarting | student guided by teachers reached from-scratch performance in almost 10x fewer steps on DMLab-30, final +42% | Teacher-guided RL from the rule Brain | [confirmed: abstract] |
| Jump-Start RL | guide policy creates a curriculum of start states; sample complexity can drop from exponential to polynomial in horizon | Start RL episodes from states reached by the rule Brain or from real-log snapshots | [confirmed: abstract] |
| Invalid action masking | masking scales with the size of the invalid-action space where penalties fail to explore | Mask illegal actions with the same rules as `enforce_legal` | [confirmed: abstract; penalty-only table seen] |
| KataGo | 50x less compute than comparable AlphaZero reproductions, mostly from general (non-Go) improvements | Small-net search plus self-play can be made far cheaper than the original AlphaZero recipe | [confirmed: abstract] |
| Gumbel AlphaZero/MuZero | policy improvement that works with **few** simulations | If we add search-based training or test-time search, use few-simulation variants | [confirmed: abstract] |
| Stochastic MuZero / ISMCTS | search with afterstates/chance nodes; search over information sets for hidden information | DD1 combat is highly stochastic and partly hidden (monster choice): use chance-aware search, not deterministic tree search | [confirmed: abstracts] |

## 3. Techniques, one by one

Each item: what it is, how it applies to DD1, expected effect, effort, risk.

### 3.1 Fast Rust combat simulator (foundation)
- **Per-env state as one small fixed-size struct**: 4 hero slots, 4 monster slots (size-2 monsters occupy two ranks), each actor with HP, stress, stats, a fixed-capacity buff array (e.g. `arrayvec`-style inline storage), status bitflags (stunned, marked, guarded, riposte, bleed/blight stacks, death's door). Target a few KB per env so thousands of envs fit in L2/L3 [inferred].
- **Bit masks for ranks**: `.launch` and `.target` in `.info.darkest` are rank digit lists [confirmed, `game-install-inventory.md` 4.1]; encode each as a 4-bit mask at load time. The legal-action mask for a hero becomes `launch_mask & (1 << my_rank)` plus `target_mask & occupied_mask` with `@`/`~` flags: a few bit operations per skill, no allocation [inferred].
- **No allocation in the step loop**: all tables (skills, effects, monster brains, rules constants) are parsed once from the data files into flat arrays indexed by small integer IDs (strings only at load time). Check with a counting global allocator in a test (PoC B2).
- **Struct-of-arrays where it pays**: the sim itself is branchy (hit/crit rolls, effect chains), so SIMD inside one env gains little [inferred]. SoA pays at the **batch** level: feature vectors of N envs are written into one preallocated `[N x F]` f32 buffer that feeds the network directly (the PufferLib pattern of writing observations into shared preallocated arrays) [confirmed pattern, adapted].
- **Parallelism**: Rayon over chunks of envs, one chunk per physical core; each chunk steps its envs, writes features into its slice of the batch buffer, then one batched network call serves all envs. No locks or channels per step. Expected near-linear scaling to the number of physical cores for the sim part [inferred]; measure (B4).
- **Determinism**: per-env named PRNG (`rand_pcg` or `rand_xoshiro`), never `SmallRng`, whose algorithm and output are documented as non-portable across versions and platforms [confirmed, rand docs]. Seed = hash(run seed, env index, episode counter). Use **separate streams per purpose** (attack rolls, monster brain choice, encounter generation) so that changing one action does not shift every later random number; this makes paired comparisons tighter (3.13) [inferred].
- **Data-driven content**: heroes, skills, effects, monsters and monster brains come from the install's `.darkest` and JSON files (165 brain IDs with typed desire lists in `raid/ai/base.monster_brains.json`, global constants in `shared/rules.json`) [confirmed, `game-install-inventory.md` 4.2-4.5]. No hand-coded per-monster logic except where the data cannot express a mechanic; such mechanics are listed and their fights flagged "unsupported" (excluded from training rather than guessed, CLAUDE.md rule 3).
- **Effect**: real game about 1,000-1,500 decisions/hour [inferred from Orak's waits]; simulator target **at least 200k steps/s per core with a random legal policy** [assumption, set below mini-spire's 145k/s per env including Python bindings because DD1 effects are richer; to be replaced by B1]. Effort: high (largest single work item). Risk: fidelity (3.2).

### 3.2 Simulator validation against real logs (cheap, mandatory)
- **Mechanic-level tests first**: compare per-mechanic distributions, not only fight outcomes. For each logged real action: hit/miss, crit, damage roll, effect application, monster skill and target choice. Mechanic-level checks need hundreds of samples per mechanic, while whole-fight outcome checks need far more [inferred].
- **Replay tests**: from a logged pre-fight state (saves are written during dungeons [confirmed: `persist.raid.json` holds battle state]; how often during battle is pending E3/E4), run the simulator with the logged hero actions many times and check that the logged outcome lies inside the simulated distribution (per-fight p-value; flag systematic misses).
- **Golden fixtures**: every confirmed real-game observation becomes a deterministic regression test (seeded sim state plus expected bounds).
- **Monster brain check**: monster skill/target frequencies in real logs vs the desire weights in the brain data; a chi-square style test per brain with enough samples.
- **Sources of logs**: advice-mode logs (rank 2 data, after consent) and the save-timing experiment runs. A few dozen real fights already catch gross errors [inferred].
- Effect: prevents training on a wrong world (the costliest possible waste). Effort: medium. Risk: E3/E4 may show that battle saves are too sparse; then validation relies on screen-read values (Phase 2).

### 3.3 Per-combat sub-episodes and early termination
- Train combat as **one fight = one episode** with explicit start states (party, ranks, HP, stress, buffs, enemy group), not as part of whole expeditions. Episodes are short (a handful of rounds) [inferred], so credit assignment is easy and GAE horizons are small.
- **Truncation**: cap rounds (DD1 has a stall counter, `round_stall_count` in the raid save [confirmed, Orak sample fields], and a passed-turn stress rule in `rules.json` [confirmed]); end the episode when the outcome is decided (all enemies dead or only corpses left, party wiped, retreat succeeded); treat truncation correctly (bootstrap the value, do not mark as terminal) [inferred: standard PPO practice].
- **Start-state sampling**: mix (a) generated encounters from dungeon/monster data, (b) states reached by the rule Brain mid-fight (JSRL-style start-state curriculum), (c) snapshots from real logs.
- Effect: large reduction in wasted steps vs whole-expedition episodes [inferred: 2-5x for combat learning]. Effort: low once the sim exists. Risk: low.

### 3.4 Action space and masking
- DD1 combat actions are small and discrete: 4 selected skills x target rank (1-4 enemy or 1-4 ally; area skills have one target choice), move forward/back, pass, plus in-combat items [inferred from `.info.darkest` fields]. A flat fixed action vector of about 40 entries with a legal mask is enough.
- Mask with the **same legal-action code** as the shipped `enforce_legal` (shared crate `dd-core`), so sim training and real play never disagree about legality.
- Effect: masking is the standard fix where penalties fail to explore [confirmed, masking paper; also listed as critical for the microRTS agents in the PPO implementation-details post]. Effort: low. Risk: low.

### 3.5 State representation and "consequence" features
- Structured feature vector (no pixels in the policy): per actor class/monster ID **embedding** plus numeric stats, ranks, HP, stress, statuses, skill readiness; plus **precomputed per-action consequences**: hit chance, expected damage, crit chance, kill probability, stun/move chance, expected stress impact. These are cheap to compute in the sim and in the real game from the same code.
- AlphaDefect reports that removing entity identities collapsed the agent and removing engine-computed consequences cost 8.3 points of win rate [confirmed: abstract]. For a small CPU net this matters more, because the net does not have to learn the combat arithmetic [inferred].
- **State abstraction** for generalization: monster features from data attributes (type tags, resistances, skill summaries) besides the ID, so unseen or rare monsters get sensible inputs [inferred]. Canonicalize nothing about ranks (position matters in DD1).
- Effect: several-fold sample efficiency [inferred]. Effort: low-medium. Risk: feature drift between sim and real input; prevented by one shared feature extractor.

### 3.6 Small models, CPU batching, and the burn question
- Network: shared or separate MLP trunks of 2 x 128 or 2 x 256 units, policy head over the masked action vector, value heads per scope (design 11.2). The PPO implementation-details post notes that separate policy and value networks clearly do better in simple environments [confirmed]; measure both.
- Cost model [assumption]: a 2 x 256 MLP on about 300 inputs is about 0.15M multiply-adds per sample; at an achieved 10 GFLOP/s per core one forward pass is about 30 µs, and one PPO sample costs about 1 forward (rollout) + 4 epochs x (forward + backward) = about 13 forward-equivalents, so about 0.4 ms of core time. On 8 cores that is about 20k trained samples/s; a 2 x 128 net is about 2.5x faster. **The network, not the sim, sets the speed** (mini-spire saw the same: 145k env steps/s vs 4.3k training steps/s [partial]).
- **Batch all envs into one matmul per step**: per-sample calls are dominated by overhead [inferred].
- **burn `flex` vs hand-written fused MLP (P1b)**: for nets this small, per-op framework overhead and allocation can dominate the arithmetic [inferred]. The ML PoC should measure burn `flex` against a hand-written f32 MLP with fused forward/backward and Adam (row-major, cache-blocked matmul, autovectorized inner loops). If the hand-written path is several times faster, it is a speed reason to use P1b for the policy net even if burn works (ADR 2.4 already allows P1b).
- **Quantization**: not useful for training (needs f32 gradients). For inference a 2 x 256 MLP already runs in tens of µs, far below the HUD's "tens of ms" target (ADR 4.4) [inferred]; int8 is unnecessary. Low priority.
- Effect: 2-10x between careless and careful implementations [inferred]. Effort: medium. Risk: burn churn (ADR risk 1).

### 3.7 Rule-Brain bootstrap: imitation then RL
- The rule Brain (roadmap Phase 2) must run inside the simulator on the same `Observation` and legal-action types. Then:
  1. **Behavior cloning** on millions of rule-Brain decisions generated in the sim (minutes of compute [assumption]).
  2. **DAgger-style relabeling**: run the cloned policy, ask the rule Brain what it would do in the states the clone reaches, retrain. DAgger addresses the distribution shift of plain cloning [confirmed: Ross et al. abstract].
  3. **RL with a teacher term** (kickstarting: an auxiliary loss toward the teacher that decays so the student can surpass it) [confirmed: Kickstarting abstract], and/or **JSRL** start states (3.3).
- Effect: other domains report up to about 10x fewer steps [confirmed for DMLab]; for us [assumption] 2-10x fewer PPO steps to beat the rule Brain, and no long random-play phase. Effort: low (once the rule Brain runs in the sim). Risk: a bad rule Brain teaches bad habits; the decaying teacher weight limits this; Orak shows low-quality imitation data hurts [confirmed], so imitate only the better rule variants and quality-filter human logs.

### 3.8 Curriculum
- Order fights from easy to hard: level-1 dungeon groups -> mixed groups -> champion levels -> bosses; parties from strong standard comps to random comps; full HP/low stress to damaged/stressed starts. Curriculum in RL sequences tasks so that problems too hard from scratch become learnable and environment interaction is reduced [confirmed: Narvekar et al. survey abstract].
- **Automatic hard-fight mining** [inferred]: keep a per-encounter-type win-rate table and sample more often where the policy loses or the value error is high (a prioritized-replay-of-levels idea). Cheap to implement in the episode sampler.
- Effect: 1.5-3x [assumption]. Effort: low. Risk: low (keep a fixed held-out evaluation set so the curriculum does not bias the metric).

### 3.9 Reward shaping
- Sparse terminal reward (fight won/lost, heroes alive) plus **potential-based shaping** on HP fraction, stress, enemy HP fraction and death's-door state. Potential-based shaping keeps the optimal policy unchanged (Ng, Harada, Russell 1999; the invariance result is also restated in later work that extends it to stochastic games) [partial: known result; abstracts seen did not restate it verbatim]. Non-potential bonuses (e.g. per-kill rewards) can change the optimum and are avoided.
- Effect: faster credit assignment in longer fights [inferred: 1.5-2x]. Effort: low. Risk: low with the potential form.

### 3.10 Hierarchical decomposition and a combat-outcome surrogate
Layers as in design section 4 (combat, dungeon, embark, town, campaign). Training them jointly end to end would need AlphaDefect-scale data (billions of decisions) [confirmed scale]. Instead:
- **Combat**: RL on per-fight episodes (above).
- **Combat-outcome surrogate**: once the combat policy is trained, fit a small model (or reuse the fight value head with extra outputs) that predicts the **distribution** of fight results: win/retreat/wipe probabilities, HP and stress lost per hero, deaths, rounds, loot. Validate it against full-sim fights. Expedition-level training then samples fight outcomes from the surrogate instead of simulating every fight step by step.
- **Dungeon/expedition**: RL or search over rooms, hallways, torch, provisions, camping and retreat, using the surrogate. Effect for this layer [assumption]: 10-100x fewer simulated steps per expedition episode.
- **Embark/town/campaign**: start with **rules + search over a coarse model** (expected expedition outcome from the expedition value head, gold/stress/roster bookkeeping). Learn these layers only if rules clearly lose; their decisions are few per week and their data is the most expensive to simulate. This keeps the "clear the game" goal reachable without whole-game RL.
- The STS2 showcase uses this structure (separate models per decision type, combat first, embeddings reused) [partial].
- Effect: makes whole-game training feasible on CPU at all. Effort: medium. Risk: surrogate error compounds over long expeditions; mitigate by periodic full-sim checks and by retraining the surrogate when the combat policy changes.

### 3.11 Search: at decision time and as a training signal
- **Test-time search** in the shipped exe (the simulator crate is pure Rust, so it can ship): at each combat decision, run short chance-aware rollouts or a shallow expectimax/ISMCTS over the top-k policy actions, leaves scored by the value head. Monster choices and rolls are sampled from the brain data and rules (no access to the game's RNG, unlike sts_lightspeed's known-RNG search [confirmed]). AlphaDefect gained 3-6 points of win rate from lookahead used only when the top action was below 90% probability [partial: news summary of the paper].
- The same rollouts give the HUD's "simulator-rollout estimate" (design 11.1) at no extra cost.
- **Search as a training target** (AlphaZero style) is more expensive per sample; if used, prefer few-simulation variants (Gumbel AlphaZero/MuZero [confirmed]) and chance nodes (Stochastic MuZero, ISMCTS [confirmed]). KataGo shows such pipelines can be made about 50x cheaper than the original [confirmed], but it is still the costliest option here. Recommendation: test-time search first (no training cost), search-based training only if PPO plateaus.
- Effect: +several points of win rate with zero extra training [partial]. Effort: medium. Risk: decision latency; cap rollouts by time budget.

### 3.12 Self-play, leagues and population-based training
- DD1 is single-agent against data-driven monster brains. There is no opponent to co-train, so leagues and self-play in the AlphaStar sense do not apply; "self-play" here means simulator rollouts [inferred].
- **PBT** tunes hyperparameters during training with a population [confirmed: Jaderberg et al. abstract], but on one CPU a population of N divides throughput by N. Use instead: a short fixed sweep (learning rate, entropy, net width) on a small fight set at the start, then fixed settings. Optional later: PBT with a population of 4 during overnight runs.
- Effect: avoids wasted long runs with bad settings. Effort: low. Risk: low.

### 3.13 Evaluation that costs less (common random numbers)
- Compare two policies on the **same seeds** (same encounters, same random streams per purpose, 3.1). Paired differences have much lower variance than independent runs, so fewer evaluation fights are needed for the same confidence [inferred: standard variance reduction].
- Keep a fixed held-out fight set and report win rate, deaths and stress with confidence intervals.
- Effect: 2-5x fewer evaluation episodes [assumption]. Effort: low.

### 3.14 PPO implementation details that affect speed
From the PPO implementation-details post [confirmed]: per-minibatch advantage normalization, orthogonal init (small gain on the policy output), linear learning-rate decay, Adam epsilon 1e-5, gradient-norm clip 0.5, shuffled minibatches; value-loss clipping may hurt. More envs raise throughput but can lower sample efficiency, so judge by wall-clock time. Write these into `dd-train` from the start; each missing detail can silently cost a multiple of the run time [inferred].

### 3.15 Offline RL and imitation from the user's play logs
- Advice-mode logs are small (one human, about 1,000 decisions per hour of play [inferred]). Their best uses, in order: (1) simulator validation (3.2), (2) start states for training (3.3), (3) a held-out real-world evaluation set, (4) a small imitation term for town/expedition layers where the rule Brain is weak.
- Offline RL methods such as IQL can improve on the behavior in a dataset without querying unseen actions and fine-tune well online [confirmed: abstract], but with this little data and a simulator available, online RL in the sim is cheaper [inferred]. Low priority.
- Quality filter: keep only logs from successful expeditions or weight by outcome (Orak's low-score data hurt) [confirmed].
- Cheapest logging: the save copies already taken for state reading (town and dungeon state, per expedition) plus the decision log; the user's action is inferred from state changes (ADR 4.7 rank 2).

### 3.16 Video data
- VPT trained an inverse-dynamics model on a small labeled set, pseudo-labeled large unlabeled video, and used it for a behavioral prior [confirmed: abstract]. For DD1 the labels would come from our own logged play (screen + action), and our screen recognizer (Phase 2) would do the state extraction.
- Cost: high (resolution/UI/language variants, edited videos, terms/copyright review per design 4). Benefit: expert town/campaign decisions, the layer hardest to simulate. Keep at low priority (unchanged from ADR 4.7); revisit only if town rules are the limiting factor after Phase 6.

### 3.17 GPU, SIMD and other low-level options
- The local GPU is weak (U7) and burn GPU backends add native toolkits (ADR 1.1). For MLPs this small, CPU batching is enough [inferred]. Not recommended.
- Explicit SIMD (`std::simd` is nightly; crates exist) is only worth it inside the hand-written matmul if autovectorization falls short in B3 [inferred]. The sim step itself is branchy; SIMD there is low value.
- burn `cpu` backend (vendored LLVM/MLIR) stays a dev-only exception candidate (ADR 1.1); measure it in the PoC only if `flex` and hand-written are both too slow.

## 4. Ranked list

Impact = expected wall-clock reduction to a policy that beats the rule Brain. Effort and risk: L/M/H.

| Rank | Technique | Section | Impact | Effort | Risk | Note |
|---|---|---|---|---|---|---|
| 1 | Native Rust combat sim: data-driven, zero-alloc step, bit-mask legality, Rayon, deterministic named PRNG | 3.1 | enabling, about 10^5x over real game | H | M (fidelity) | Critical path |
| 2 | Per-combat sub-episodes, truncation, start-state sampling | 3.3 | 2-5x | L | L | Needs 1 |
| 3 | Action masking via shared `enforce_legal` code | 3.4 | large (avoids failure to learn) | L | L | Same code in sim and real game |
| 4 | Batched small MLP; measure burn `flex` vs hand-written fused MLP | 3.6 | 2-10x on training throughput | M | M | Decides P1 vs P1b for the policy net on speed grounds |
| 5 | Consequence features + entity embeddings | 3.5 | several-fold sample efficiency | L-M | L | Shared feature extractor |
| 6 | Rule-Brain bootstrap: BC -> DAgger -> kickstarted PPO / JSRL starts | 3.7 | 2-10x fewer RL steps | L | M | Rule Brain must run in the sim |
| 7 | Mechanic-level sim validation + replay tests vs real logs | 3.2 | prevents wasted training | M | M (E3/E4 dependent) | Mandatory before trusting any sim result |
| 8 | Hierarchy + combat-outcome surrogate for expedition training; town by rules + search | 3.10 | 10-100x for upper layers; makes whole game feasible | M | M | Surrogate retrained per policy change |
| 9 | Curriculum + hard-fight mining | 3.8 | 1.5-3x | L | L | Fixed held-out eval set |
| 10 | Potential-based reward shaping | 3.9 | 1.5-2x | L | L | |
| 11 | PPO implementation details | 3.14 | avoids multi-x losses | L | L | |
| 12 | Paired evaluation with common random numbers | 3.13 | 2-5x cheaper evaluation | L | L | Separate RNG streams |
| 13 | Test-time search (chance-aware, value-head leaves) | 3.11 | +win rate at zero training cost | M | M (latency) | Also feeds HUD rollout estimates |
| 14 | Short hyperparameter sweep (PBT optional later) | 3.12 | avoids bad long runs | L | L | |
| 15 | Search-based training (Gumbel/Stochastic MuZero style) | 3.11 | uncertain | H | H | Only if PPO plateaus |
| 16 | Offline RL from user logs (IQL) | 3.15 | low | M | M | Logs better used for validation |
| 17 | Video extraction (VPT-style IDM) | 3.16 | low now | H | H | Unchanged low priority |
| 18 | Quantization, GPU, explicit SIMD | 3.6, 3.17 | low | M | M | Not needed at this scale |

## 5. What to measure first (PoC benchmarks)

Run on the developer PC (CPU only), release build, results recorded as an ADR 0001 amendment next to follow-up 7. Thresholds are **planning targets** [assumption]; if a target is missed by a wide margin, revisit the plan, not just the code.

| # | Benchmark | Setup | Target | Decides |
|---|---|---|---|---|
| B1 | Sim raw throughput | 1 core, random legal policy, fixed set of 50 generated fights from real data files | at least 200k steps/s/core | Sim design adequate |
| B2 | Allocation in the step loop | counting global allocator in a test | 0 allocations per step after warm-up | Zero-alloc rule held |
| B3 | Network throughput | MLP 2x128 and 2x256, batch 256-4096, forward and forward+backward+Adam; burn `flex` vs hand-written fused | hand-written or burn at least 5 GFLOP/s per core achieved | P1 vs P1b for the policy net (speed reason) |
| B4 | End-to-end PPO throughput and scaling | combat env + PPO on 1, 2, 4, all physical cores | at least 10k trained steps/s on 8 cores; scaling efficiency at least 70% | Wall-clock budget below |
| B5 | Learning speed | steps to 90% of the rule Brain's win rate on the held-out set: from scratch vs after BC | BC start at least 2x faster | Bootstrap value |
| B6 | Determinism | same seed -> bit-identical trajectory across runs and across thread counts | 100% identical | Replays, paired eval |
| B7 | Inference latency in the exe | 1 core, `flex` or hand-written, one decision incl. feature extraction | under 5 ms (HUD target "tens of ms") | Room for test-time search |
| B8 | Fidelity (once real logs exist) | mechanic-level tests (3.2) | no mechanic outside its tolerance; failures listed | Sim trusted for training |

B1-B4 and B6-B7 need no game and can start as soon as `dd-data` parses heroes, monsters, skills, effects and brains. B5 needs the rule Brain in the sim. B8 needs real logs.

## 6. Recommended pipeline and order

1. **ML PoC (Phase 1, extended)**: B3 on a toy env; decide burn `flex` vs hand-written MLP for the policy net on measured speed (ADR 2.4 P1b already allowed).
2. **`dd-sim` v0** as soon as `dd-data` parses combat data (inside Phase 1, not after it): base-game heroes and the first dungeon's monsters, data-driven, deterministic, zero-alloc; B1, B2, B6.
3. **Shared `dd-core` pieces**: legal-action mask, feature extractor with consequence features, action encoding, used identically by sim, rule Brain, trainer and exe.
4. **Rule Brain runs in the sim** (written against `dd-core` types in Phase 2, tested in the sim first): baseline win rate on the held-out fight set.
5. **BC + DAgger from the rule Brain**, then **masked PPO with a decaying teacher term**, curriculum, potential-based shaping, per-fight episodes; B4, B5. Acceptance: beats the rule Brain in the sim on the held-out set with paired seeds.
6. **Validation against real logs** (as soon as advice-mode/save logs exist): B8; fix the sim, retrain (cheap at this point).
7. **Real-game comparison** of the combat model vs the rule Brain (Phase 3 test slot), then optional **test-time search** (B7 budget).
8. **Combat-outcome surrogate** -> **expedition layer** (RL or search over the surrogate), with periodic full-sim checks (Phase 4).
9. **Town/embark/campaign**: rules + search over a coarse model; learned models only where rules lose (Phases 5-6).
10. Low priority, only if needed: search-based training, offline RL from logs, video.

## 7. Estimated wall-clock on a CPU-only machine

Assumed machine: 8 physical cores with AVX2, 16-32 GB RAM [assumption]. All rows are **estimates** to be replaced by B1-B5.

| Stage | Data volume [assumption] | Throughput [assumption] | Compute time |
|---|---|---|---|
| BC from rule Brain (combat) | 2-5M decisions generated in the sim | sim about 1M steps/s on 8 cores; training about 50k samples/s | about 2-10 min |
| Masked PPO, one combat run | 50-300M decisions | 15-50k trained steps/s | about 0.3-6 h |
| Hyperparameter sweep (8 short runs of 20M) | 160M decisions | same | about 1-3 h |
| Combat total incl. reruns after validation fixes | 3-5 full runs | same | about 1-2 days of machine time, mostly overnight |
| Combat-outcome surrogate | 5-20M simulated fights' summaries | sim + small regression | under 1 h |
| Expedition layer over the surrogate | 10-50M decisions | 20-50k/s | about 0.5-2 h per run |
| Town/campaign | rules + search, no RL at first | - | none |
| For comparison: 100M decisions in the real game | - | about 1,200 decisions/h | about 9-10 years |

The compute side is small. The **engineering of the simulator and its validation is the real critical path** (weeks of implementation), so the plan pulls `dd-sim` forward and gates training on benchmarks.

## 8. Open risks

1. **Simulator fidelity** (highest): DD1 has many effect interactions (riposte, guard, marks, stealth, size-2 monsters, corpses, shuffles, summons, captures, DLC mechanics). Unsupported mechanics must be excluded, not guessed. A policy that exploits a sim bug wastes the run; mechanic-level validation (3.2) is the guard.
2. **Battle-state logging depends on E3/E4**: if battle saves are sparse, real-log validation needs Phase 2 screen recognition, which delays B8.
3. **burn speed/maturity for tiny nets**: may force P1b (hand-written) for the policy net; acceptable under ADR 2.4, costs gradient-check work.
4. **Surrogate error in hierarchical training**: compounding errors over long expeditions; periodic full-sim checks and retraining.
5. **Rule-Brain bias**: imitation can lock in bad habits; decaying teacher weight, and judge only by outcome.
6. **Whole-game scope**: AlphaDefect needed billions of decisions for one full roguelike [confirmed]; our CPU budget relies on decomposition and on rules for town/campaign. If rules cannot clear the game, a much larger training budget or a different approach will be needed [inferred].
7. **Throughput assumptions are unmeasured**: every number for our code in sections 3-7 is an assumption until B1-B7 run.
8. **Determinism across thread counts** needs care (floating-point reduction order in batched training); determinism is required for the sim, best-effort for training.

## 9. Sources consulted (2026-12)

- mini-spire blog (C++ Slay the Spire fight, maskable PPO on M1 CPU): https://rhp.bearblog.dev/mini-spire/
- sts_lightspeed README: https://github.com/gamerpuppy/sts_lightspeed
- PufferLib 2.0 (RLJ 2025): https://rlj.cs.umass.edu/2025/papers/RLJ_RLC_2025_151.pdf ; PufferLib arXiv 2406.12905; PufferLib docs page (mintlify)
- EnvPool: https://arxiv.org/abs/2206.10558
- AlphaDefect (STS2): https://arxiv.org/abs/2611.31076 ; news summary: https://automaton-media.com/articles/newsjp/20261126-481134/
- STS2 showcase: https://cmcour.github.io/sts2Showcase/
- Orak: https://arxiv.org/pdf/2506.03610 (DD tables and fine-tuning tables; appendix partly read)
- Invalid action masking: https://arxiv.org/abs/2006.14171
- The 37 implementation details of PPO: https://iclr-blog-track.github.io/2022/03/25/ppo-implementation-details
- Kickstarting: https://arxiv.org/abs/1803.03835
- Jump-Start RL: https://arxiv.org/abs/2204.02372
- DAgger: https://proceedings.mlr.press/v15/ross11a.html
- Curriculum survey: https://arxiv.org/abs/2003.04960
- Potential-based shaping: Ng, Harada, Russell 1999 (ICML; index page https://www.cs.utexas.edu/~shivaram/readings/b2hd-NgHR1999.html), extension to stochastic games https://arxiv.org/abs/1401.3907
- Population Based Training: https://arxiv.org/abs/1711.09846
- KataGo: https://arxiv.org/abs/1902.10565
- Gumbel AlphaZero/MuZero: https://iclr.cc/virtual/2022/poster/6418
- Stochastic MuZero: https://iclr.cc/virtual/2022/poster/6832
- ISMCTS: https://eprints.whiterose.ac.uk/id/eprint/75048/
- IQL: https://arxiv.org/abs/2110.06169
- VPT: https://arxiv.org/abs/2206.11795
- rand `SmallRng` docs (non-portable; use rand_pcg/rand_xoshiro for reproducibility): https://docs.rs/rand/latest/rand/rngs/struct.SmallRng.html
- Project docs: `docs/research/orak-dd1-state.md`, `docs/research/game-install-inventory.md`, ADR 0001.
- Not read (fetch service limit): the alphaStS repository page; its claims are not used here.
