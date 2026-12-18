#!/usr/bin/env bash
# test-pi-herdr-kit.sh — pi/herdr-kit.ts with a fake pi ExtensionAPI and a fake hc (node strips the types).
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
EXT="$SCRIPT_DIR/../pi/herdr-kit.ts"
PASS=0
FAIL=0

if ! node --experimental-strip-types -e '' >/dev/null 2>&1; then
  echo "  skip: node with --experimental-strip-types not available"
  exit 0
fi

check() {
  if [[ "$2" == 0 ]]; then
    printf "  \033[32m✓\033[0m %s\n" "$1"
    PASS=$((PASS + 1))
  else
    printf "  \033[31m✗\033[0m %s\n    %s\n" "$1" "${3:-}" >&2
    FAIL=$((FAIL + 1))
  fi
}

# drive <scenario>: prints one line per hc call ("label t9 bg=...", "send t2k ..."), in the order they ran.
# Env for the fake hc: SELF (hc get <own address> JSON), PARENT (hc get <parent> JSON), LS (hc ls --json), LABEL_DELAY_MS.
# A "warn <text>" line is a warning pi's UI would show.
drive() {
  node --experimental-strip-types --no-warnings --input-type=module -e '
    const ext = (await import(process.argv[1])).default;
    const handlers = {};
    const calls = [];
    const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
    const pi = {
      on: (ev, fn) => { handlers[ev] = fn; },
      exec: async (cmd, args) => {
        if (args[0] === "label") {
          // The first (set) write is slow, the clear is fast: they must still land in call order.
          if (args[2] !== "bg=") await sleep(Number(process.env.LABEL_DELAY_MS ?? 0));
          calls.push(args.join(" "));
          return { code: 0, stdout: "" };
        }
        if (args[0] === "get") return { code: 0, stdout: args[1] === process.env.HC_TERMINAL_ID ? process.env.SELF : process.env.PARENT };
        if (args[0] === "ls") return process.env.LS ? { code: 0, stdout: process.env.LS } : { code: 1, stdout: "" };
        calls.push(args.join(" "));
        return { code: 0, stdout: "" };
      },
    };
    ext(pi);
    const ctx = { hasUI: true, ui: { notify: (m) => calls.push("warn " + m) } };
    const emit = async (ev, e) => handlers[ev] && (await handlers[ev](e ?? {}, ctx));
    const bash = (command) => emit("tool_execution_start", { toolName: "bash", args: { command } });
    switch (process.argv[2]) {
      case "quick": await emit("agent_start"); await emit("agent_settled"); break;
      case "aborted": await emit("agent_start"); await emit("agent_settled", { aborted: true }); break;
      case "long": await emit("agent_start"); await sleep(60); await emit("agent_settled"); break;
      case "race": await emit("agent_start"); await sleep(5); await emit("agent_settled"); break;
      case "reported": await emit("agent_start"); await bash("hc send t2k \"done: see /tmp/x\""); await emit("agent_settled"); break;
      case "reported-other": await emit("agent_start"); await bash("hc send t2kx hi; hc read t2k"); await emit("agent_settled"); break;
      case "repeat-start": await emit("agent_start"); await sleep(20); await emit("agent_start"); await sleep(25); await emit("agent_settled"); break;
      case "shutdown": await emit("agent_start"); await sleep(60); await emit("session_shutdown"); break;
      case "no-settled": await emit("agent_start"); await emit("agent_end"); await emit("input", {}); await emit("agent_start"); await emit("agent_end"); await emit("input", {}); break;
      case "steer": await emit("agent_start"); await emit("agent_end"); await emit("input", { streamingBehavior: "steer" }); await emit("agent_settled"); break;
      case "no-start": await emit("turn_start"); await emit("turn_start"); break;
      case "none": break;
    }
    await sleep(Number(process.env.LABEL_DELAY_MS ?? 0) + 30);
    console.log(calls.join("\n"));
  ' "$EXT" "$1"
}

export HC_TERMINAL_ID=t9
export SELF='{"parent":"t2k","name":"pi-x"}'
export PARENT='{"status":{"app":"claude-code","state":"working"}}'

echo "parent alert"
out=$(drive quick)
check "settled: one send to the parent" "$([[ "$out" == "send t2k finished with nothing left running. Result: hc read t9 (name: pi-x)" ]] && echo 0 || echo 1)" "$out"
out=$(drive aborted)
check "aborted: no send" "$([[ -z "$out" ]] && echo 0 || echo 1)" "$out"
out=$(HERDR_NO_CHILD_ALERT=1 drive quick)
check "opt-out: no send" "$([[ -z "$out" ]] && echo 0 || echo 1)" "$out"
out=$(PARENT='{"status":null}' drive quick)
check "parent is a plain shell: no send" "$([[ -z "$out" ]] && echo 0 || echo 1)" "$out"
out=$(SELF='{"parent":"--force","name":"x"}' drive quick)
check "parent that looks like an option: no send" "$([[ -z "$out" ]] && echo 0 || echo 1)" "$out"
# shellcheck disable=SC2016 # literal $(...) on purpose: it must never run
out=$(SELF='{"parent":"ares/t2k","name":"Evil\nName $(x)"}' drive quick)
check "remote parent: address marked as on another machine, name sanitized" "$([[ "$out" == 'send ares/t2k finished with nothing left running. Result: hc read <machine>/t9 (name: vilamex), <machine> as hc ls shows it' ]] && echo 0 || echo 1)" "$out"
out=$(HC_TERMINAL_ID='t9;x' drive quick)
check "unsafe own address: inert" "$([[ -z "$out" ]] && echo 0 || echo 1)" "$out"

echo "alert dedupe"
out=$(drive reported)
check "the run already ran hc send <parent>: no alert" "$([[ -z "$out" ]] && echo 0 || echo 1)" "$out"
out=$(drive reported-other)
check "hc send to another terminal (t2kx), parent only read: alert" "$([[ "$out" == send\ t2k\ * ]] && echo 0 || echo 1)" "$out"
out=$(LS='{"terminals":[{"address":"t3","parent":"t9","state":"live","status":"working"}]}' drive quick)
check "a child terminal still working: no alert" "$([[ -z "$out" ]] && echo 0 || echo 1)" "$out"
out=$(LS='{"terminals":[{"address":"t3","parent":"t9","state":"live","status":"done"},{"address":"t4","parent":"t1","state":"live","status":"working"}]}' drive quick)
check "own child done, someone else's working: alert" "$([[ "$out" == send\ t2k\ * ]] && echo 0 || echo 1)" "$out"

echo "pi event drift"
out=$(drive no-settled)
check "no agent_settled: one warning, not repeated" "$([[ "$(grep -c '^warn .*agent_settled' <<<"$out")" == 1 ]] && echo 0 || echo 1)" "$out"
out=$(drive steer)
check "steering input mid-run is not mistaken for a missing settle" "$(! grep -q '^warn' <<<"$out" && grep -q '^send' <<<"$out" && echo 0 || echo 1)" "$out"
out=$(drive no-start)
check "turns without agent_start: one warning" "$([[ "$(grep -c '^warn .*agent_start' <<<"$out")" == 1 ]] && echo 0 || echo 1)" "$out"
out=$(drive quick)
check "normal run: no warning" "$(! grep -q '^warn' <<<"$out" && echo 0 || echo 1)" "$out"

echo "long-run label"
out=$(HERDR_PI_LONG_MIN=0.0003 drive long)
check "long run: turn label written, then cleared, then the alert" "$(grep -q '^label t9 bg={"v":1,.*"type":"turn"' <<<"$out" && [[ "$(sed -n 2p <<<"$out")" == "label t9 bg=" && "$(sed -n 3p <<<"$out")" == send* ]] && echo 0 || echo 1)" "$out"
out=$(drive long)
check "short run: no label at all" "$(! grep -q '^label' <<<"$out" && echo 0 || echo 1)" "$out"
out=$(HERDR_PI_LONG_MIN=abc drive long)
check "non-numeric HERDR_PI_LONG_MIN: default (no label on a short run)" "$(! grep -q '^label' <<<"$out" && echo 0 || echo 1)" "$out"
out=$(HERDR_PI_LONG_MIN=0 LABEL_DELAY_MS=80 drive race)
check "slow label write then the clear: the clear lands last" "$([[ "$(grep '^label' <<<"$out" | tail -n1)" == "label t9 bg=" ]] && echo 0 || echo 1)" "$out"

out=$(HERDR_PI_LONG_MIN=0.0005 drive repeat-start)
check "a repeated agent_start (retry) keeps the first start time" "$(grep -q '^label t9 bg={' <<<"$out" && echo 0 || echo 1)" "$out"
out=$(HERDR_PI_LONG_MIN=0.0003 drive long)
check "label carries w (write time)" "$(sed -n 1p <<<"$out" | sed 's/^label t9 bg=//' | jq -e '.w == .at and .w > 0' >/dev/null && echo 0 || echo 1)" "$out"
out=$(HERDR_PI_LONG_MIN=0.0003 drive shutdown)
check "session_shutdown mid-run clears the label, no alert" "$([[ "$(tail -n1 <<<"$out")" == "label t9 bg=" ]] && ! grep -q '^send' <<<"$out" && echo 0 || echo 1)" "$out"

echo "Results: $PASS passed, $FAIL failed"
[[ "$FAIL" -eq 0 ]]
