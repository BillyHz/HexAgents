# HexAgents Security Model

HexAgents is designed as a **local-first, human-in-the-loop** multi-agent orchestration platform. Security boundaries are enforced in pure Rust (`hexagents-domain`, `hexagents-policy`, `hexagents-storage`) independently of any desktop or CLI client.

## Core Security Invariants

1. **Human Authority Over Approvals**
   - Observed agent states (`working`, `blocked`, `idle`, `completed`, `failed`, `cancelled`, `unknown`) NEVER authorize automatic permission approvals.
   - `AgentState::authorizes_auto_approval()` is a `const fn` returning `false`, and `ApprovalBroker::assert_state_never_approves()` unconditionally rejects state-derived approvals.
   - Protected actions require an explicit `ApprovalRequest` approved by a human operator, which issues a short-lived, single-action, single-use `ApprovalToken` bound to `(request_id, run_id, action, expires_at)`.
   - `ApprovalBroker::verify_and_consume_token` rejects forged, tampered, expired, replayed, wrong-run, and wrong-action tokens.

2. **Workspace Path Confinement**
   - `PolicyEngine::validate_path_within(workspace_root, candidate_path)` confines file operations strictly inside the active workspace or Git worktree.
   - Blocks lexical traversal (`../../etc/passwd`, `..\..\Windows\System32`), cross-drive escapes on Windows, UNC paths (`\\server\share`), NUL bytes, and symlinks pointing outside the workspace root.

3. **Structured Command Execution & Injection Defense**
   - Adapters build structured `LaunchPlan` argv vectors with `uses_shell = false`; HexAgents never passes untrusted strings to a shell interpreter.
   - `PolicyEngine::evaluate_command(cmd, args)` rejects shell chaining and substitution metacharacters (`;`, `&&`, `||`, `|`, backticks, `$(`, control characters) with `PolicyError::CommandInjection`.
   - Catastrophic commands (e.g., `rm -rf /`, `mkfs.*`) are denied outright.
   - Protected commands require explicit human approval:
     - **Destructive Git:** `git push --force` / `-f` / `--force-with-lease`, `git reset --hard`, `git clean -f`/`-fd`, `git branch -D`.
     - **Package / Release Publishing:** `npm publish`, `pnpm publish`, `yarn publish`, `cargo publish`, `gh release`, `twine upload`.
     - **Remote Execution:** `ssh`, `scp`, `sftp`, remote `rsync`.
     - **Privilege Escalation:** `sudo`, `su`, `runas`, `doas`, `pkexec`.

4. **Adapter Permission Boundaries**
   - `PolicyEngine::verify_adapter_permission` enforces least privilege:
     - `AdapterPermission::SecretAccess` is unconditionally denied for all adapters (trusted or untrusted).
     - Untrusted adapters are denied all privileged permissions (`WriteWorkspace`, `ExecuteShell`, `GitWrite`, `NetworkAccess`, `SecretAccess`) even if declared.
     - Trusted adapters may only exercise permissions explicitly declared in `AdapterPermissions`.

5. **Credential Isolation & Secret Redaction**
   - Provider authentication remains owned by each provider CLI (`claude`, `codex`, `opencode`, `cursor-agent`). HexAgents never copies provider credentials into SQLite or config files.
   - `hexagents_domain::redact_secrets` and `redact_json_string` run in linear time (no regex backtracking) before writing prompts, terminal logs, artifacts, and events to SQLite, and again as defense-in-depth during `hexagents audit export` and `hexagents diagnostics`.
