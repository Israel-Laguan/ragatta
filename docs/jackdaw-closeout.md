# Ragatta closeout: the editor continues in Il Teatrino

20 December 2026

Ragatta reached its planned M-009 implementation. The follow-on shot editor lives in [Il Teatrino](https://github.com/Israel-Laguan/il_teatrino), an extension for [Jackdaw](https://github.com/jbuehler23/jackdaw). We chose Jackdaw as the editor foundation instead of continuing to build and maintain a minimal editor ourselves. Ragatta remains the existing scene compositor, headless renderer and source of domain experience; its desktop app and APIs remain in this repository.

## Why Jackdaw

Jackdaw already provides a scene hierarchy, selection, transform and light inspectors, a viewport, scene storage, history, dockable windows and extension and automation interfaces. Building these in a separate editor would keep requiring work on general editor behavior alongside the shot-authoring features we actually want. An extension lets Il Teatrino concentrate on cuts, character posing, capture and other filmmaking tools while using Jackdaw's existing Bevy-based environment.

The decision followed a Matrix stress test on Jackdaw 0.20.2 and Il Teatrino 0.3.1. An exporter evaluated Ragatta shots and built a Jackdaw scene with 996 character roots across four selected shots. Extension operators applied sampled frames and produced PBR captures; comparisons against the corresponding Ragatta references were very close. Repeat captures matched within one editor session. This demonstrated that the editor and extension approach could handle a demanding representative scene, not that every Ragatta scene or feature had been ported.

A separate warm-capture comparison on one Linux machine measured median completed PNG times of 347 ms for Jackdaw and 363–364 ms for two Ragatta release runs. Ragatta used substantially less warm peak resident memory (about 566 MiB versus 1,436 MiB). The workflows kept different scenes resident and performed different setup work, so these figures are context, not a general performance ranking. The decision is primarily about gaining an extensible editor foundation, not a claim that Jackdaw is universally faster or lighter.

The detailed experiment, scripts, captures and benchmark results are in the local `input/jackdaw-explore/matrix-lab` sandbox. Ragatta ignores `input/` and `renders/`, so those artifacts are not included in a clean checkout.

## Boundary and remaining work

Jackdaw owns general editing infrastructure; Il Teatrino develops the shot-specific editor experience. The experiment used Ragatta's frame evaluation and rig math to produce samples, with the extension mapping those samples to the live editor scene. This is a demonstrated prototype boundary and a direction for reuse, not a claim that the complete Ragatta runtime or its contracts have been integrated into Il Teatrino.

The test also exposed work still needed: reliable editing and capture across reloads, isolation of preview changes from saved scene data, stronger asset-readiness and capture coordination, and validated rig profiles. It sampled selected frames and tested repeatability within one session; it did not establish correctness for arbitrary scenes, all frames or other hardware. Jackdaw also carries editor and viewport memory overhead, and extension builds and editor restarts add iteration cost.

The earlier [seed plan](il-teatrino-seed.md) records a proposed crate-by-crate extraction and attribution review. It predates this decision and should not be read as the implementation of the current extension. Future development and its priorities belong in the [Il Teatrino repository](https://github.com/Israel-Laguan/il_teatrino).
