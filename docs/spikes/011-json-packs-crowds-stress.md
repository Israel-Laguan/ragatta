# Spike 011: JSON scenes with asset packs and crowds (the "woman in red" stress test)

Status: done · Date: 2026-12-15 · Milestone: M-006 · Follows: S-009 (YAML) and its "reuse" discussion

## Question

Can plain JSON scenes and libraries handle **asset packs** (many models in one file) and **crowds** (dozens of animated people in
several scenes and cuts) well enough, or is a new format or construct needed? As a test case, four scenes block out the
"woman in red" sequence from *The Matrix* (1999): the walk, Neo bumping into a passerby, Neo seeing the woman in red, and Neo
turning back to find an agent where she stood. Only generic CC-BY assets are used; nothing from the film.

## What was built

| File | What |
|------|------|
| `spikes/s011-matrix-stress/library.json` | 17 assets (16 from 6 Sketchfab downloads, plus a `builtin:box` gun proxy) (all CC-BY, attribution per asset). Two packs are used through `sourceNode`: one road tile from a 25-tile pack, tree/bench/lamp from a 167-node city diorama, 7 people from one "Background People" file |
| `spikes/s011-matrix-stress/gen_scenes.py` | ~470-line stdlib generator (grew over the rounds; the counts in this table are from round 1, see the scale line under round 2 below for later figures): street (14 road tiles), 18 props, city backdrop, a seeded crowd (36 walkers + 10 standing), heroes, cameras, beats |
| `spikes/s011-matrix-stress/out/scene-{1-walk,2-bump,3-red,4-agent}.json` | 4 scenes × 2 cuts each, 78–79 placements and 72–78 beats each, ~50 KB each |
| `spikes/s011-matrix-stress/lineup.json` | Calibration scene: every asset once (scale, `sourceNode`, clips) |

Downloads are not committed (`/input` is ignored). To reproduce, fetch the UIDs below with
`tools/sketchfab/sketchfab_dl.py <UID> --out input/sketchfab`, then `python3 -I spikes/s011-matrix-stress/gen_scenes.py` and
`ragatta-cli cuts --library spikes/s011-matrix-stress/library.json --scene spikes/s011-matrix-stress/out/scene-3-red.json --out-dir out --sheet`.

`d9df5cfa079f4da8a18ef1372c00d01c` road pack · `8e1ba8a437c4460eaaa643953eaf79d0` city street pack ·
`7d601a034c1c45e68151bddf386e48b3` low poly male · `07eeb124d210402bbc061e543d0b97a1` low poly female ·
`b6f6740f883b4749abac47af0045a9dd` business man (25 clips) · `90c6afc1f0374bed98ecf404d9ce228c` background people

## Results

**It works.** All four scenes load through `reconcile` and render: the busy street, the bump at frame 68 (checked with
`sequence`), the woman in red walking toward Neo's point of view, and the agent standing where she was.

| Measure | Result |
|---------|--------|
| `cuts --sheet` (2 cuts × start/end, 960×540, 79 placements, shadows on) | ~2.0 s per scene, including process start |
| `sequence`, one frame at 480×270 | ~1.5 s per frame including process start |
| JSON per scene | ~50 KB; **~70% is the shared set and crowd** (36% identical placements, 34% crowd beats) |
| Variants via `materialOverrides` | woman in red = `{"clothing": "#D0101A"}` on the female citizen; 10 crowd colours the same way |
| Variety from one pack file | 7 background people from one glTF, one `sourceNode` each |

## What broke, most important first

1. **Clip names silently map to the wrong animation (bug; fixed by B-014, historical).** The runtime treats a clip's *position* in `AssetDef.clips` as the glTF
   animation index (`crates/ragatta-runtime/src/studio.rs:272`). A hand-written library that lists only the clips it needs plays the
   wrong ones: `Rig|walk` played `jump`, and `Rig|idle` played `cycle_talking`. Nothing validates it. Workaround: list every clip in file order.
   Fix: resolve clips by name (glTF animations are named), or validate the list against the file at import.
2. **A character hidden in an earlier cut renders in bind pose (bug).** With one warm renderer (`cuts`), the agent is hidden in
   `AGENT-TURN` and shows in a T-pose in `AGENT-REVEAL`. A fresh `photo` of the same cut shows the correct idle pose. Its clip is not
   applied when the placement becomes visible.
3. **`sourceNode` assumes the item sits at its node origin.** Real packs don't:
   - the city diorama keeps each prop at its authored height (ground 3.1–3.9 m up), and `sourceNode` deliberately keeps that height;
   - the road pack bakes tile positions into the vertices (every node at the origin), so zeroing x/z does nothing;
   - Background People's `Man10`/`Woman10` nodes are empty; the meshes live under `Armature.00x`, which sits 0.44 m up.
   Every placement has to cancel these offsets itself (`GROUND_Y`, `TILE`, `BG_Y` in the generator). For a crowd or forest that
   means repeating the same number on every entry. Fix: an asset-level `pivot`/offset (`[x, y, z]` added to the node) in `AssetDef`, so the
   library fixes the asset once.
4. **One library per run.** `--library` takes one file, so packs can't be kept as separate library files
   (`city.json`, `people.json`). Here they share one file. Fix: repeatable `--library` (and the same in the app/API).
5. **Coverage duplicates beats.** Beats live inside a cut, so two angles on the same action (`BUMP-SIDE`, `BUMP-CLOSE`) carry the
   same 78 beats twice. Crowd continuity across cuts also has to be computed by hand (`crowd_beats(..., t0)`).
6. **`materialOverrides` tints rather than replaces** a textured slot: "brown" on the citizen's textured clothing renders purple.
   Red happens to work because that texture is light. Worth stating in the schema docs. A texture override (T-009) is the exact option.
7. **No idle on most characters.** The citizen models have only `walking`, and a placement without a clip shows the T-pose. That's an
   asset limitation, not ours, but it limits crowd scenes. The business man pack (25 clips) covered the agent.

Scale was not an issue once measured: the citizens needed `unitScale: 0.55` and the city pack `0.01`; the lineup scene shows it in one render.

## What this says about format and reuse (S-009 follow-up)

- **JSON was fine to write**, because nobody wrote it by hand: a 200-line generator produced 200 KB. YAML anchors would not have
  helped; what repeats is the *set and crowd across files* and the *beats across cuts*, which anchors can't share between files or derive.
- Reuse that would have mattered, in order of payoff:
  1. asset `pivot` (finding 3): it removes every hand-computed offset;
  2. clip-by-name (finding 1): it makes hand-written libraries safe;
  3. a shared **set** a scene can reference (street + props + standing crowd), instead of copying it into four files;
  4. a `scatter`/crowd construct that expands deterministically from a seed (the generator's `crowd()` is the prototype);
  5. scene-level beats shared by cuts, for coverage.
- None of these needs YAML. This supports closing S-009 as "JSON-only" unless hand-authoring with comments is a goal in its own right.

## Round 2: blocking after the film (poses, cameras, close quarters)

The scenes were rebuilt to follow the real sequence, as remembered and checked against the beats sources agree on: the
synopsis at [filmsite](https://www.filmsite.org/matrix1999.html) and the line and gun reveal in the transcripts. There's no public
shot list, and the 1996 screenplay draft does not contain the scene. Ten cuts on one 26-second timeline:

| Scene | Cuts |
|-------|------|
| 1 walk | WALK-WIDE (high wide, lockstep crowd) · WALK-TRACK (camera backing up ahead of Neo and Morpheus) |
| 2 bump | BUMP-FRONT (a pair walks into Neo's shoulder, 0.25 m between centres) · BUMP-LOOK (Neo glances back) |
| 3 red | RED-POV (she walks at Neo's eye line) · RED-LOOK (waist-up, she turns her head to him) · RED-WATCH (over his shoulder as she leaves) |
| 4 agent | AGENT-ASK (Morpheus turns to Neo) · AGENT-GUN (Neo turns into the agent's aimed arm, gun at the hand) · FREEZE (the crowd stops mid-step) |

Scale of the round-2 scenes: ~245 lockstep walkers, 287–289 placements, up to 744 beats, 250–344 KB of JSON per scene (the generator has since grown to 12 cuts and 279–459 placements per scene).
A `cuts` render of a scene takes under 3 s, and the first+last-frame sheets for all 10 cuts take 33 s in total.

### What worked

- **One canonical pose table for three rigs.** `boneMap` maps Rigify-style names to each rig. `Mapped {sign, axes}` absorbed the business-man
  rig's mirrored arm axes (`sign: [-1, 1, -1]`) and its legs, which swing on Z (`axes: [2, 1, 0]`). Seven poses (`stand`, `stride`,
  `look_l/r`, `look_back`, `aim`, `flinch`) are shared unchanged. The Mixamo male and female use different node suffixes (`_056` vs `_057`), and the map hides that.
- **Close quarters.** A pair passes through Neo's shoulder, and lanes pass within 0.65–0.85 m. Nothing breaks; meshes simply interpenetrate,
  which is expected without collision.
- **Freeze** as a pose override: every walker gets `poseOrAnim: "stride"` and a speed-0 path. That's 245 overrides per anchor, but it works.

### What broke or was missing

8. **`cuts` and `photo` ignore beats and clip time (preview bug; fixed by B-016, historical).** They jump to a cut's anchor (`SwitchCut`), while only `sequence` runs
   `state_at`. Every path-driven character renders at its *base* position, so a contact sheet of a blocked scene shows the wrong people
   in the wrong places. Round 1's "start and end look identical" was this. Workaround: render the first and last frame with `sequence`.
9. **`NamedPose.sourceClip` / `sampleTimeSec` are never read by the runtime (fixed by B-017/T-051, historical).** A pose can't be "the walk clip frozen at 0.3 s". The freeze
   pose had to be hand-built from bone overrides.
10. **Bone tags are never rendered (fixed by B-018, historical).** They're editable in the app, but no runtime code reads them, so a prop can't follow a bone. The gun is a
    separate placement positioned by hand at the computed hand position.
11. **No pose layered over a clip.** A placement plays a clip *or* holds a pose, so "walk while turning the head" is impossible. The head turns are
    static poses on a moving path (legs slide), framed waist-up to hide it.
12. **Finding bone axes takes a lab.** Each rig needed 2–3 renders of candidate overrides (`renders/matrix/pose-lab.jpg`). Mixamo's arm X
    alone swings the arms *behind* the back. Not a bug, but a bone-axis preview in the app would save most of it.
13. **`builtin:box` can't be coloured** (fixed wall material), so the gun is a beige block.
14. **B-015 was reported again**: the agent hidden in AGENT-ASK was expected to T-pose in AGENT-GUN, so he was moved off-stage (`x = -200`). Afterwards B-015 could not be reproduced (hiding him works, and the generator does so now); treat it as an unconfirmed report.

## Recommendation

File the bugs (1, 2, 8, 9, 10). Add asset `pivot` and repeatable `--library` as small tasks, because they're what make packs usable. Keep
shared sets, `scatter` and scene-level beats for a spec once a second production scene needs them. The generator stays as a
working example and regression scene for crowds.
