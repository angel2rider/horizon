# Clean-room rewrite of shader pack support

> Published on 2026-11-08 as the record of the shader-pack clean room (#6739, #1555). The text is as written in
> October 2026, except that local paths, machine names and the names of private files are replaced by a
> description of what they were, and the last section was added. Nothing else was changed.

Horizon's first shader pack support was written from another loader's source code, under a licence we do not meet,
and it is being removed. This folder holds what is needed to bring the feature back without taking anyone's code: a
specification written from public documentation, and the rules that keep the people who implement it away from
everything else.

## Files

| File | What it is | Who writes it |
|---|---|---|
| [shader-packs-spec.md](shader-packs-spec.md) | The specification: pack layout, programs and their order, `shaders.properties`, the uniform/attribute/sampler interface, render targets, shadow map, settings UI, open questions, sources | spec team |
| [provenance-log.md](provenance-log.md) | Every source the spec team read for the current revision, with revisions and hashes, and every incident | spec team |
| `questions/Q-NNN.md` (created when needed) | One question from the implementer per file | implementer |
| `decisions.md` (created when needed) | The implementer's answer to each open question of the spec, with the test that settled it | implementer |

## Two teams, two sets of sources

Each team is a separate person or agent session. Nobody moves from the spec team to the implementation team or back.
An agent session that has read any forbidden material is disqualified for both roles.

| | Spec team | Implementation team |
|---|---|---|
| May read | Public documentation of the pack format for pack authors (OptiFine's `shaders.txt` / `shaders.properties` docs, the `shaders.properties` documentation site, ShaderDoc, the shaderLABS wiki, tutorials about writing packs); the GLSL and OpenGL specifications; packs' own `.properties` and `.lang` files and folder layout; Minecraft 26.3 | **This folder only** (the spec, its open questions, the answers to its questions); Minecraft 26.3 (the project's reference, as for every Horizon feature); wgpu and naga documentation; Horizon's code outside the removed shader feature |
| May use | web search and fetch for documentation pages; local copies of public packs | running shader packs inside Horizon as black boxes and looking at the result; the packs' own `.properties` and `.lang` files when a test needs them |
| Never | source or binaries of Iris, OptiFine, Oculus, Canvas, Sodium or any other loader or renderer; Horizon's removed shader code (`crates/horizon-shaderpack`, `java_pack.rs`, `gfx/java_stages.rs`, `gfx/java_terrain.rs`, `gfx/pack_stages.rs`, `shader_pack.rs`, `docs/shader-packs.md`, `docs/java-packs.md`), its git history and its MRs; "how X does it" answers built from code | everything in the spec team's "Never" column, **and** the documentation the spec team read (the spec is the only channel), old Horizon notes, reports or issues about the removed feature, and `git log` / `git show` / `git blame` of the removed paths |

The Khronos GLSL and OpenGL specifications are public standards the spec cites by section. Whether the implementation
team may read them directly (they are needed to write a GLSL front end) is Ludovic's call; the spec team's
recommendation is yes, because they describe the language, not any loader.

Running another loader to look at a pack's output is not part of this process. If a comparison with real output is
needed, the spec team records the observation (what was seen, with which pack and settings) in a new spec revision.

## Third-party rendering references

The "Never" row above is the current rule, read literally, for both teams: no source or binaries of Iris,
OptiFine, Oculus, Canvas, Sodium or **any other loader or renderer**, and no "how X does it" answer built from
code. That includes independent rendering engines, however they are licensed, until Ludovic records a different
rule in this file. The allowed references today are only the ones the table above lists: public documentation of
the pack format for pack authors; the GLSL and OpenGL specifications (the implementation team may read the Khronos
specifications directly, per "Orchestrator decisions" below); packs' own `.properties` and `.lang` files and
folder layout; Minecraft 26.3; and, for the implementation team, wgpu and naga documentation, Horizon's code
outside the removed shader feature, and shader packs run in Horizon as black boxes.

[#24591](https://github.com/horizon-rust/horizon/issues/24591) asks whether some other rendering projects could be
used as references after a licence and provenance check. For that issue only the licences and descriptive
documents (README and licence files) were read; **no code of these projects was opened, and no provenance audit
has been done**:

| Project | Licence as checked for #24591 | Open points |
|---|---|---|
| Luanti | Code LGPL-2.1-or-later | Media under separate licences |
| kajiya | MIT OR Apache-2.0, at the user's choice | None on the licence |
| Terasology | Engine Apache-2.0, art CC BY 4.0 | Modules to check one by one |
| Flywheel | MIT (`LICENSE.md` on branch `1.20.1/dev`) | None on the licence |
| Veil, Satin, VulkanMod, Lodestone | LGPL v3 text on the branches named in #24591 | "only" or "or later" not established |
| Distant Horizons | LGPL-3.0-only per `license_header.txt`, with `LICENSE.LESSER.txt` | `LICENSE.txt` holds the GPLv3 text the LGPL incorporates; that alone does not make the project plain GPL |

Nothing above clears any of these projects as a reference. A licence that Horizon could accept for code taken in
(see "Licence" in [CONTRIBUTING.md](../../CONTRIBUTING.md): a compatible licence, the copyright line and licence
notice kept, and an entry in `THIRD_PARTY_NOTICES.md`) is necessary for taking code in, but it says nothing about
where a project's own code came from. Compatibility with Iris or Sodium neither proves that a project copied
forbidden code nor rules it out. Iris, OptiFine, Oculus, Canvas, Sodium, and derivatives that copy their code stay
excluded either way, and an audit would not read their sources or binaries. An audit can document its limits; it
cannot guarantee that no copy exists anywhere. Adding a notice or attribution cannot cure copied code or a
forbidden provenance.

Until Ludovic answers #24591, therefore:

- Do not read the code of the projects above, or of any other loader or renderer, to inform Horizon's general
  renderer or the clean-room implementation — and do not pass architectural recommendations drawn from such code
  to either team, even without excerpts. Paraphrasing is still "how X does it".
- Treat reading such code as reading forbidden material. Under the rules above, a session that has read forbidden
  material is disqualified for both teams, and nobody moves between teams. That includes a mixed session that read
  both outside references and Horizon material: do not hand its material (for example the private guide described
  in #24591) to the project or to either team unless Ludovic agrees.
- If shader-pack or other clean-room work seems to need a rendering reference that is not listed above, stop
  before reading it and ask in the issue instead. Reviewers of the implementation follow the same "never" list,
  and each implementation MR keeps the input manifest described below, so what was read stays checkable.
- Outside the clean-room teams, do not rely on #24591 as clearing these projects either: ask before using one to
  inform rendering work.

The questions in #24591 are still open and this section does not answer them: whether an independent session
outside both teams may audit a candidate and which restrictions then apply to it; whether components that pass an
audit may inform only the general renderer or also the clean-room implementation; whether architectural
recommendations may be passed on without excerpts; who may audit a mixed session's material, and to which team it
may be passed; and the shader-pack product questions (whether `IRIS_FEATURE_*` should stay wholly undefined — the
current orchestrator decision below — or be defined for supported features only, still without `IS_IRIS` or
`IRIS_VERSION`; whether `MC_GL_VERSION` / `MC_GLSL_VERSION` should move from 330 to 430 or 460; whether decisions
tuned against another loader run as a black box should be recorded in `decisions.md` as "to be re-justified" or
redone from the spec; and whether a pack requiring an unsupported feature is refused, as the spec says for
`iris.features.required`, or loaded with a warning). When Ludovic decides, the answer is recorded under
"Orchestrator decisions" below, and only then changes this section.

## Workflow

1. **Spec.** The spec team writes `shader-packs-spec.md`, tags each statement with its source, and lists in section 9
   every point the documentation leaves open or contradicts. Each revision updates the revision line at the top,
   `provenance-log.md`, and a short changelog at the end of the spec.
2. **Implementation.** The implementation team builds the feature in Horizon from the spec, in Rust on wgpu/naga,
   following Horizon's usual rules (small MRs, harnesses, both single-player paths, `pr_ready.py`). Every MR body says
   which spec revision it implements and links the decisions it relied on.
3. **Open questions.** For each OQ of section 9 the implementer decides from first principles and from tests (packs
   run in Horizon, vanilla 26.3, the GL conventions in spec 5.5), and records the decision and the test in
   `decisions.md`. A decision is never taken from another implementation, its code, its issue tracker or its changelog.
4. **Questions back to the spec team.** When the spec is unclear, the implementer writes `questions/Q-NNN.md`: the
   spec section, the question, and what was observed. It contains no code from anywhere else and no guess about how
   another loader does it. The spec team answers only with a new revision of the spec (a clarified section, a new OQ,
   or a recorded observation), with sources. Answers are never code, pseudo-code taken from an implementation, or
   "loader X does Y".
5. **Review.** Reviewers of the implementation MRs follow the same "never" list as the implementer. Reviews compare
   against the spec, vanilla and observed output only.

## Showing the result is independent

- **Provenance per section:** spec section 11 maps each section to its sources; `provenance-log.md` pins every source
  to a revision and hash. Anyone can check a statement against the public document it cites.
- **Input manifest:** each implementation MR lists what its author read: the spec revision, the questions and answers,
  `decisions.md` entries, the vanilla classes and the wgpu/naga pages it relied on.
- **Session records:** the orchestrator keeps the names of the agent sessions that did the spec and the
  implementation, and confirms that no implementation session was ever given a forbidden path, file or link.
- **Name tripwire:** CI or the reviewer greps the new code, comments, commits and MRs for internal names of other
  loaders (those listed in the maintainer's private agent rules, such as `AlphaTests`, `BlendModeOverride`, `ShadowMatrices`,
  `ShaderPackScreen`, JCPP). The interface names a pack uses (uniform names, keys, file names) are format facts from the
  spec and are expected.
- **Decisions on record:** every behaviour the documentation does not fix is traced to a `decisions.md` entry and its
  test, not to anyone's code.

## Current state

- Revision 1 of the spec: 2026-10-24.
- No implementation has started. The removal of the old feature (`shaders-remove-1`) is a separate task.

## Orchestrator decisions (2026-10-24)

- The implementation team **may read the Khronos GLSL and OpenGL specifications** directly. They are public language standards, not any loader.
- **OQ-2: Horizon does not define another loader's identity macros** (`IS_IRIS`, `IRIS_VERSION`, `IRIS_FEATURE_*`, or OptiFine's version macro if one names OptiFine itself). Horizon is not that loader, and pretending to be it is how the complaint started. Packs that branch on those macros get their non-Iris path. The format's documented `MC_*` macros are defined.
- The old Rust spike is no longer in this folder. It was moved out of every agent's reach, to a private archive outside every repository.
- The implementation starts only after the removal MR (shaders-remove-1) has merged, in a fresh worktree of that main.

## Since publication (2026-11-08)

- The implementation is `crates/horizon-shaders` ([docs/shaders.md](../shaders.md) covers Horizon's own WGSL packs).
  Its first slices were written by the implementation team above; later contributors did not have the spec, which
  was private until now.
- Not published: the implementer's question files and the implementation plan, which were working notes.
