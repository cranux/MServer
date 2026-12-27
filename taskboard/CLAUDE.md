# Project Engineering Guide

This file defines the engineering habits for TaskBoard. Follow the repository's facts, keep changes small and explicit, and verify every claim with the code or a command.

## 1. Working principles

- Start from the problem's essential action. Prefer the smallest design that solves it.
- Read the relevant documentation, source code, tests, and configuration before editing.
- Fix root causes. Do not hide defects with downstream guards, silent fallbacks, or duplicated paths.
- Build missing capability at the lowest appropriate layer before adding orchestration above it.
- Keep one source of truth for each rule. Delete obsolete paths when a replacement is complete.
- Treat security, compatibility, and performance as design constraints to validate, not excuses for extra indirection.
- Keep the requested scope visible. Flag adjacent cleanup instead of quietly expanding the change.
- Never guess about behavior that can be checked in the repository.

## 2. Understand before editing

Before implementation, write down:

1. The user's intended outcome in one sentence.
2. The files and modules that implement the behavior today.
3. The inputs, outputs, and contracts that cross each affected boundary.
4. The tests and commands that can prove the change works.
5. Any ambiguity that could lead to two materially different implementations.

Ask for clarification when the goal, scope, data migration, or destructive effect has more than one reasonable interpretation. For a small, reversible documentation or typo change, state the assumption and proceed.

Use this sequence:

```
Understand → plan → implement → verify → report
```

A small change may combine the first two steps, but it still needs an explicit scope and a verification command.

## 3. Repository map

| Area | Responsibility |
|---|---|
| `server/src/http` | REST endpoints, authentication, request validation, error translation, SSE |
| `server/src/mcp` | MCP transport and tool registration |
| `server/src/service` | Business orchestration and the single write path |
| `server/src/logic` | Pure rules, schemas, conversion, ordering, and policy calculations |
| `server/src/store` | SQLite access and atomic persistence operations |
| `server/src/storage` | File byte storage and cleanup |
| `server/src/integrations` | External API adapters |
| `web/src/api` | Browser-side HTTP and event adapters |
| `web/src/features` | UI features and view composition |
| `server/scripts/bundle.mjs` | Packs everything for MServer, which embeds it when it is compiled |
| `docs` | Current architecture, deployment instructions, and diagrams |

The server owns business behavior. The browser presents state and coordinates user actions through the API.

## 4. Layering rules

TaskBoard uses one-way dependencies:

```
User layer:      HTTP · MCP · UI · storage adapters
                       │
                       ▼
Business layer:  services · orchestration · authorization · error translation
                       │
                       ▼
Logic layer:     pure functions · schemas · policies · format conversion
```

- HTTP, MCP, UI, stores, persistence, and external adapters belong to the user-facing boundary.
- Services assemble inputs, call stores and pure logic, enforce business rules, translate errors, and emit events.
- Logic functions accept arguments and return values. They do not read global state, environment variables, request objects, or files.
- Stores perform atomic data operations. They do not decide business policy or format user-facing output.
- The UI must not call stores directly. It must go through a business-facing API or service boundary.
- Lower layers must not import or call higher layers.
- A trivial forwarding method is acceptable when it gives callers a stable boundary.

When two modules collaborate, define the contract explicitly:

| Module | Input | Output | Depends on |
|---|---|---|---|
| Caller | validated values | domain result or typed error | callee contract |
| Callee | declared input | declared output | lower-level contracts only |

## 5. Design rules

### Single responsibility

A function or class should have one sentence of purpose. Split code when one unit parses input, makes a business decision, and performs I/O at the same time.

### One-line composition

The caller should express the business action in one clear call. Keep argument assembly, validation, error details, and state transitions inside the responsible boundary.

```ts
const result = service.updateTask(input);
```

### Black-box modules

Modules communicate through arguments, return values, and declared files. Avoid hidden globals, implicit coupling, and shared mutable state. A module should be movable with its declared dependencies and still be understandable.

### Base capability first

For each new behavior:

1. Reduce the request to a verb.
2. Search for an existing capability.
3. If it exists, compose it through the correct boundary.
4. If it does not exist, add it at the lowest suitable layer first.
5. Keep orchestration above that capability thin and explicit.

Do not add a wrapper merely to compensate for a missing base capability. Do not maintain a deprecated second implementation.

### Errors and fallbacks

- Let the layer that detects an error provide a specific error.
- Translate errors only at the boundary that speaks to the caller.
- Do not swallow errors, return misleading success, or silently switch to a second data source.
- Add fallbacks only when their trigger, correctness, and test coverage are explicit.

## 6. TaskBoard contracts

- REST and MCP share the same service layer and persistence. A write should publish the corresponding event for open browsers.
- REST authentication protects `/api/*`; MCP authentication protects `/mcp`. Keep their tokens and information boundaries separate.
- MCP output exposes task data and the file references needed by the client. Internal provenance and storage details stay behind the boundary.
- File ownership, size limits, MIME rules, and cleanup must come from the file service and its pure helpers. Do not duplicate those rules in routes or UI components.
- The project name is an explicit input to MCP operations because the server cannot infer a client's working directory.
- Browser state is view state. Business state belongs in services or the server.

## 7. Documentation and scope

Update documentation when a change affects an API contract, architecture, deployment step, security boundary, data model, or user-visible workflow.

Update the current architecture and deployment documents when the implementation changes. Keep diagrams synchronized with their source data and generated output.

Do not change unrelated formatting, rename unrelated files, or refactor stable code as part of a focused fix. Mention useful adjacent improvements separately.

## 8. Verification

Run the narrowest useful check after each meaningful edit, then run the required project checks before reporting completion:

```bash
pnpm test
pnpm typecheck
pnpm bundle
git diff --check
```

For diagram or structured-data edits, also parse the source and check that generated identifiers, labels, and links remain consistent. For user-visible changes, inspect the rendered result when practical.

A completion report must state:

- What changed and why.
- Which files or contracts were affected.
- Which commands passed, failed, or were skipped and why.
- Any remaining risk or follow-up.

Never claim a check passed without its output or an equivalent reproducible result.

## 9. Communication

Lead with the outcome. Use plain language and explain terms that a new contributor may not know. Use a table or ASCII diagram when it makes structure or comparison easier to inspect.

When alternatives are materially different, show the options, trade-offs, and recommendation before editing. When the scope is settled, keep progress updates short and concrete.

A useful delivery format is:

```
Outcome:        what changed
Reason:         why it changed
Verification:   commands and results
Risk:           none, or the specific remaining risk
Next step:      any action the user needs to take
```

## 10. Review checklist

Before submitting a change, check:

- [ ] The intended outcome and scope are clear.
- [ ] The current implementation and contracts were read first.
- [ ] The change fixes the source of the behavior.
- [ ] The dependency direction still points downward.
- [ ] UI, stores, services, and pure logic remain in their proper layers.
- [ ] There is one source of truth for each rule.
- [ ] No credentials, private paths, or generated secrets were added.
- [ ] Relevant documentation and generated artifacts are synchronized.
- [ ] Tests, type checks, builds, and diff checks were run as appropriate.
- [ ] The final report includes evidence and any remaining limitation.
