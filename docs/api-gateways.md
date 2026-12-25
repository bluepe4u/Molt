# Native API routes in Molt 0.5

Use this route when you already run a **trusted local HTTP gateway** that speaks one of the protocols below. Molt sends native model messages, not a prompt to another coding agent. The gateway handles upstream authentication, TLS and billing. Molt does **not** install a gateway or send saved API keys or CLI credentials to it. For first-party hosted connections use the separate [Direct HTTPS](direct-api.md) route. For subscription access choose **ChatGPT plan** or **Claude Code plan** in **Settings → Models** instead. Neither plan uses a gateway.

## Configure a model

1. Check the gateway's upstream destination, billing account, retention settings and model access. Bind it only to loopback. It must support the requested protocol without a client-side key, and must not execute tools itself. Protect the listener from other local clients. Molt cannot authenticate the process listening on the port.
2. In **Settings → Models → API gateways**, choose the protocol, enter a port (1–65535) and the exact model ID your gateway accepts. IDs must start with an ASCII letter or digit, use only letters, digits, `.`, `-`, `_` and fit in 128 bytes. Do not enter a URL or key. **Add API model** saves a profile, not a connection test. It sends no prompt and does not change the default model.
3. Open a **new chat** and select the model in its API group. The group shows **Gateway :<port> · API billing** and the composer shows **Gateway API**. Confirm the model, protocol and port before sending. Adding the same model on two ports creates two distinct routes.
4. **Send via API this turn** allows the message and follow-ups (within the displayed call and optional estimated dollar caps, including same-route Auto reviews). Cancel keeps the draft. A later message requires another confirmation. Shell execution follows the selected permission. Full access runs validated calls without individual review; it does not authorize API billing. In **Chat only**, Molt sends no tool definition or project context. **Plan**, **Manual** with automatic sharing, and **Auto** with sharing and no boundaries can return supported native reads through the single shell function without running a shell. Plan returns a read-only explanation for unsupported requests and can continue within the turn budget. The reply uses the original tool call ID.

A started chat stays on its protocol and port. You can select another configured model on that route between turns. Start a new chat for another destination or the subscription version of a model. **Remove** disables a profile and removes it from favorites and recents without deleting its chats. Wait for pending work to finish or cancel it first. Re-add the same protocol, port and model to resume. A matching port does not prove the same gateway is running.

## Protocol contract

Each inference uses one `POST` to `http://127.0.0.1:<port>` with the in-process Rust HTTP client, no proxy, redirects, retry or fallback. Molt does not set upstream authorization headers. The gateway must forward the appropriate native route, not just an OpenAI-compatible `/v1/chat/completions` route.

| Protocol | Required path | Tool result and usage |
| --- | --- | --- |
| [Anthropic Messages](https://platform.claude.com/docs/en/api/messages/create) | `/v1/messages` with `anthropic-version: 2023-06-01` | `tool_use` → `tool_result.tool_use_id`; input, cache creation, cache read and output tokens. |
| [OpenAI Responses](https://platform.openai.com/docs/api-reference/responses/create) | `/v1/responses` | `function_call` → `function_call_output` with the same `call_id`, not the item ID. `store: false`; input and output already include cached and reasoning tokens respectively. |
| [Google Gemini](https://ai.google.dev/api/generate-content) | `/v1beta/models/{model}:streamGenerateContent?alt=sse` (desktop) or `:generateContent` (complete) | `functionCall` → `functionResponse`, retaining optional IDs and thought signatures; prompt and total token counts. |

The desktop and `Job::run_streaming` request `text/event-stream` with `stream: true` for Messages and Responses, or the dedicated Gemini SSE path. Return complete UTF-8 events separated by blank lines. Only public answer text goes to the preview. Finish with `message_stop` after final usage, `response.completed` with the full output and usage, or one Gemini `STOP` candidate with usage. Close the response body cleanly. Truncation, invalid tool arguments, provider errors or repeated terminals discard the turn. `application/json` on the **same** request can supply a complete response instead; there is no second POST. The headless example and `Job::run` retain the non-streaming protocol.

In **Auto**, a separate review request uses complete JSON (not SSE), a reviewer model on the same protocol and port, the independent review prompt and no tools. See [Auto mode](implementation.md#auto-mode--host-side-command-review) for the payload and decision rules. A blocked result retains the original tool correlation, not the reviewer model’s metadata.

For tool-enabled agent calls Molt supplies **one** function, `shell(command: string, timeout_s: integer)`, with a timeout of 1–86,400 seconds by default on desktop. The normal approval checks still apply. The adapters support a deliberately small, text-only subset: one completed answer **or** one shell proposal and valid usage. Text may come before the call. It can appear in the live preview but is not a command, is not added to the chat and is not saved. Text after a call, parallel calls, refusals represented by unsupported blocks, unfinished frames, unknown tools and malformed arguments stop the turn. For Responses, a non-null response refusal or a refusal content part in an output item or stream stops processing even if a later completion contains a valid function call. Never promote a later frame over a refusal. A JSON example in any text is never a command. Exact IDs in the [capability registry](direct-api.md#capabilities-and-costs) have model-specific reasoning controls; other IDs use provider defaults.

Turn input includes the working transcript, supplied attachments, working directory, runtime description, meter and real command results. Opaque replay data (including OpenAI encrypted reasoning for a tool call, Gemini thought signatures, and Claude's signed thinking and text before a call, unchanged and in order) stays in memory. Replay requires the same model and a real matching result. Restored sessions and rewritten context retain text, not replay metadata or grants. Raw provider failures are not copied into chat. The [desktop budgets](implementation.md#per-message-budgets) limit encoded input by catalog window (2 MB for unknown models) and each inference to 120 seconds idle and 30 minutes total. Responses are capped at 1 MiB per event and assembled response (8 MiB total SSE framing and data). Check the gateway locally if a request fails. Stop interrupts the local client, not necessarily upstream processing or charges. Token counts are not prices, credits or spending caps.

**Anthropic output limit.** Molt sends `max_tokens` 64,000 for streamed requests and 16,000 for complete ones, never above the model's catalog limit. Unknown model IDs use 8,192. Thinking counts toward this limit. A reply that stops with `max_tokens` is discarded with its own message, even when it contains a call.

**OpenAI keepalives.** `keepalive` events in a Responses stream are skipped. They reset the idle limit, not the total limit, and never finish a reply. Other unknown events still end the request.

**Claude message history.** Claude accepts signed thinking only if the tool and all earlier messages are unchanged. Molt therefore keeps each runtime status it sent before a command in place and adds new text only at the end, including the notice about a personal edit. The last status is the current one. Before each request Molt compares the history with the one that produced each call. After a context rewrite or a new command time limit it returns the affected calls and results without their thinking. Claude then works without that earlier reasoning. The kept statuses stay in memory, count toward the input limit and are not in the chat or the editable transcript.

**Anthropic prompt caching.** Agent and chat requests carry two `cache_control` markers with the default five-minute lifetime: one on the system prompt, which also covers the tool, and one on the last history message. The new runtime status after it is cached from the next call on. The gateway must forward both markers. Cache writes cost more than plain input and cache reads cost less, so a single short turn can cost slightly more. Auto reviews are not cached. Molt sends no cache settings to OpenAI or Gemini.

## Terminal and offline checks

Run `cargo test --locked --no-default-features --test gateway` to exercise the same jobs through disposable loopback listeners. No service, API keys or account required. [The tests](../tests/gateway.rs) use a temporary project, synthetic frames and the platform shell.

To use **your own** gateway with the [terminal example](../examples/headless.rs), replace the protocol (`anthropic`, `openai` or `gemini`), port, model ID and trusted directory:

```sh
cargo run --release --locked --no-default-features --example headless -- \
  --api openai 8181 example-model . 'Explain the repository layout.'
```

This command can incur charges **after** you type `send api` in an interactive terminal. Each shell proposal then requires its own `run N`. Neither prompt accepts piped input. Omit `--api <protocol> <port>` to use the original Ollama route.
