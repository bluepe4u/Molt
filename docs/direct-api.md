# Direct HTTPS · Molt 0.5

Choose this route for a provider API account. It needs neither a subscription CLI nor a gateway. It is **not** a way to spend a Claude Code, ChatGPT or Gemini subscription. Provider credits, quota and charges depend on the API account. [Local gateways](api-gateways.md) remain separate and never receive a Molt API key.

## Set up a model

1. In **Settings → Models → Direct API**, select Anthropic, OpenAI or Gemini. Paste a standard provider API key only into **New API key**. Do not put it in a chat, shell command, model ID, issue or screenshot.
2. Choose **Save → Save to OS**. Each service has one slot. Replacing it changes the account used by **all** direct chats on that service. **Check** reads the local entry; it does not contact the provider. An unavailable or locked OS store is an error, not a reason to save a file.
3. Choose a **Presets** entry or enter an exact API model ID. **Add direct model** makes it available in the composer. Saving a profile does not validate access or send a request.
4. Optionally [verify live](#verify-live). Then open a new chat, choose the **Direct · HTTPS** group and select a reasoning level. In the per-turn confirmation check the model, origin and API billing. Cancel to keep your draft. A chat cannot silently change from a subscription or gateway to direct HTTPS, even with the same model ID.
5. **Remove** only removes a model profile. **Delete → Delete key** removes the shared OS entry, not the chats and not the provider-side key. Revoke compromised or retired keys at the provider. Finish active turns before rotating accounts. Restoring a profile or changing a key can make earlier conversation context available to a different API account on the next confirmed turn.

| Service | Fixed HTTPS destination | Credential header |
| --- | --- | --- |
| [Anthropic Messages](https://platform.claude.com/docs/en/api/messages/create) | `api.anthropic.com/v1/messages` | `x-api-key` |
| [OpenAI Responses](https://platform.openai.com/docs/api-reference/responses/create) | `api.openai.com/v1/responses` | `Authorization: Bearer …` |
| [Gemini generateContent](https://ai.google.dev/api/generate-content) | `generativelanguage.googleapis.com/v1beta/models/{id}:streamGenerateContent?alt=sse` or `:generateContent` | `x-goog-api-key` |

Desktop conversations request incremental SSE. The isolated verification prompt, terminal example and tool-free [Auto reviews](implementation.md#auto-mode--host-side-command-review) request complete JSON. Auto reviews are extra, potentially billable calls to the same official origin under that turn’s confirmation. Verification alone does not test streaming.

Direct requests use an in-process Rust HTTP client with verified TLS, built-in WebPKI roots, no proxy, no redirects and no automatic retries. Custom origins and arbitrary authorization headers are unsupported. The regular [native protocol limits](api-gateways.md#protocol-contract) and one-script approval rules apply. Stops interrupt local HTTP, not necessarily processing or billing upstream. Do not approve scripts you do not trust: the shell runs as you, not in a sandbox.

### Credential storage

`com.bluepe4u.Molt.api.v1` identifies the service, and the fixed destination hostname identifies the account slot. Molt uses macOS Keychain, Windows Credential Manager or Linux Secret Service over the session D-Bus (requires a running unlocked backend such as GNOME Keyring). The OS may request access. There is no plaintext fallback, subscription-token import, environment-key lookup, URL query key or CLI argument for a secret. Only the **direct** adapter reads the matching key, on a worker. Model IDs, efforts and profile references are normal preferences; keys are not.

The editor masks input and clears its undo history. Key buffers are transient and cleared on drop; the OS, clipboard and HTTP stack can have their own copies. This is not protection against software already running as you. A provider's request logging and data retention policies still apply. OpenAI requests set `store: false`.

## Verify live

**Verify live… → Send paid check** uses the saved key for one potentially billable request to the displayed provider and model. It sends only `Reply with exactly MOLT_OK` and protocol options (Auto effort, output limit 512). No project path, shell definition, files, conversation history, user draft or runtime prompt. The check succeeds only on a completed text response with exactly that answer. Failure, quota exhaustion or cancellation does not trigger a fallback. A failed or interrupted check may still be billed. A successful check proves basic inference for that model and account, not tool, effort or pricing compatibility.

The terminal host offers the same check. After storing a key in Settings, choose **one** of the following examples, substituting a model your API account supports. Type `verify api` interactively to authorize. No key belongs on the command line.

```sh
cargo build --release --locked --no-default-features --example headless
./target/release/examples/headless --verify anthropic claude-sonnet-4-6
./target/release/examples/headless --verify openai gpt-5.4-mini
./target/release/examples/headless --verify gemini gemini-2.5-flash
```

For a real task, use `--direct <anthropic|openai|gemini> <model> <trusted-directory> '<task>'`. That sends working context, not the isolated probe. Confirm `send direct` once per turn and decide separately for every proposed shell script. Neither prompt accepts piped input.

## Capabilities and costs

The [bundled registry](../src/provider/api/models.json) pins 48 text/tool profiles using [models.dev](https://models.dev/api.json) and Freehand's model metadata as reference, checked 2026-12-18. Context and output figures are model limits, not Molt request limits. Availability is not guaranteed. Unknown IDs use **Auto**, with no price assumed. API profiles do not expose Ultracode. On known models the selection is validated before dispatch:

- **Anthropic**: adaptive thinking and `output_config.effort` where supported; Off disables thinking. Signed thinking blocks required by tool results stay in memory, outside the editable and saved transcript.
- **OpenAI**: `reasoning.effort` values vary by model. Off maps to `none`. Reasoning tokens count within output.
- **Gemini**: thinking levels on supported 3.x/4.x profiles. On 2.5, Low/Medium/High map to budgets of 1,024/4,096/8,192 tokens. Off sets zero only on supported Flash profiles.

**Settings → Usage** includes saved conversations, not isolated verification checks. Expand a model to see uncached input, cache reads, writes, output and reasoning coverage. Reasoning is an output subset, never added twice. Missing reasoning counts are unknown. Older sessions retain totals but may lack a breakdown. Provider-reported list costs (e.g. Claude CLI) and API estimates are separate. Subscription calls are never added to estimated API spend. Gateway estimates assume the exact named model and standard upstream rates, not gateway-specific pricing.

Estimated USD = `(uncached input × input rate + cache reads × read rate + cache writes × write rate + output × output rate) / 1,000,000`. The four rates in each registry row use this order. A matching `over` tier replaces base rates above its input threshold. Missing required rates leave a call unpriced. These estimates exclude discounts, credits, special tiers, cache lifetime variations, provider-side extras, taxes and failed requests without complete usage. **They are not invoices or spending caps.**

## API equivalent for CLI usage

**Settings → Usage → API equivalent** compares observed Claude Code and Codex activity to standard API text prices. It is **not** a charge, amount saved, monthly allowance or plan utilization. It can overlap with provider-reported list prices, so the columns must not be added together. CLI activity may itself include usage credits, extra usage or provider-managed work. Only activity reported back to Molt is included.

The comparison uses per-request rates and the same cache and output accounting as the native cost estimate. Claude’s final per-model breakdown takes precedence when present; an unpriced component makes the whole request unpriced. Otherwise an exact catalog match for a single-model call is required. Workflow turns with no breakdown are not priced. Calls using unsupported aliases or missing token data stay out of the numerator. The displayed coverage counts newly tracked CLI calls. Older saved totals cannot be accurately repriced because request boundaries, tiers and subagent activity are unavailable.

**Plan limits** separates saved anonymous Claude observations from manual checks. **Check account** reads Claude sign-in and tier, not quota. Use `/usage` in Claude Code for live limits. **Refresh limits** requests ChatGPT status through Codex `app-server` over stdio, not via `exec` or OpenAI API billing. It checks the account before and after reading limits and discards inconsistent replies. No account identifiers, credit amounts or refreshed Codex limits are saved. Recheck after changing accounts; there is no polling. Percentages disappear at reset or after 15 minutes. Check `/status` in Codex if no report is available. No estimate or snapshot authorizes spending.
