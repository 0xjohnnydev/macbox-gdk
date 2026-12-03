#!/bin/sh
# macOS GPU wire-limit, AGX memory pressure, and App Nap health checker.
#
# Usage:
#   tools/macos/macos-health.sh [--last 15m | --start 'YYYY-MM-DD HH:MM:SS'] [--no-log] [--strict]
#   tools/macos/macos-health.sh watch [--strict] -- <command...>
#
# Checks:
#   1. hw.memsize vs vm.global_user_wire_limit (flags < 64 GiB on >= 48 GiB Macs).
#   2. AGXAccelerator "Alloc system memory" - "In use system memory" delta (> 1.5 GiB warns).
#   3. Kernel IOGPU "FAILED To Free" eviction count over the window (non-zero warns).
#   4. runningboardd App Nap "cpu:Y" throttles on Wine over the window (non-zero warns).
set -e

usage() {
    cat >&2 <<'EOF'
Usage:
  tools/macos/macos-health.sh [--last 15m | --start 'YYYY-MM-DD HH:MM:SS'] [--no-log] [--strict]
  tools/macos/macos-health.sh watch [--strict] -- <command...>
EOF
    exit 2
}

run_check() {
    window_mode="$1"
    window_val="$2"
    no_log="$3"
    strict="$4"

    mem=$(sysctl -n hw.memsize 2>/dev/null || echo 0)
    wire=$(sysctl -n vm.global_user_wire_limit 2>/dev/null || echo 0)
    user_wire=$(sysctl -n vm.user_wire_limit 2>/dev/null || echo 0)
    global_appnap=$(defaults read -g NSAppSleepDisabled 2>/dev/null || echo "unset")

    agx_raw=$(/usr/sbin/ioreg -r -c AGXAccelerator 2>/dev/null || true)
    agx_alloc=$(printf '%s\n' "$agx_raw" | sed -n 's/.*"Alloc system memory"=\([0-9]*\).*/\1/p' | head -n 1)
    agx_inuse=$(printf '%s\n' "$agx_raw" | sed -n 's/.*"In use system memory"=\([0-9]*\).*/\1/p' | head -n 1)
    agx_ok=1
    if [ -z "$agx_alloc" ] || [ -z "$agx_inuse" ]; then
        agx_ok=0
        agx_alloc=0
        agx_inuse=0
    fi
    peak_alloc="${5:-0}"
    peak_inuse="${6:-0}"
    peak_ok="${7:-0}"
    if [ "$peak_ok" -eq 1 ]; then
        agx_alloc="$peak_alloc"
        agx_inuse="$peak_inuse"
        agx_ok=1
    fi

    evictions="-1"
    appnap_hits="-1"
    log_err=""
    if [ "$no_log" -eq 0 ]; then
        pred='(process == "kernel" AND senderImagePath CONTAINS "IOGPU" AND eventMessage CONTAINS "FAILED To Free") OR (process == "runningboardd" AND eventMessage CONTAINS "Set AppNap state" AND eventMessage CONTAINS "wine")'
        if [ "$window_mode" = "start" ]; then
            log_flag="--start"
        else
            log_flag="--last"
        fi
        log_tmp=$(mktemp /tmp/macbox-health-log.XXXXXX)
        log_rc=0
        /usr/bin/log show "$log_flag" "$window_val" --predicate "$pred" --style compact >"$log_tmp" 2>&1 || log_rc=$?
        if [ "$log_rc" -ne 0 ]; then
            evictions="-2"
            appnap_hits="-2"
            log_err=$(head -n 1 "$log_tmp" | tr -d '\r')
        else
            evictions=$(grep -c "FAILED To Free" "$log_tmp" || true)
            appnap_hits=$(grep -c "cpu:Y" "$log_tmp" || true)
        fi
        rm -f "$log_tmp"
    fi

    python3 - "$mem" "$wire" "$user_wire" "$global_appnap" "$agx_alloc" "$agx_inuse" "$agx_ok" "$evictions" "$appnap_hits" "$log_err" "$window_mode:$window_val" "$strict" <<'PY'
import sys
mem = int(sys.argv[1])
wire = int(sys.argv[2])
user_wire = int(sys.argv[3])
global_appnap = sys.argv[4].strip()
agx_alloc = int(sys.argv[5])
agx_inuse = int(sys.argv[6])
agx_ok = int(sys.argv[7])
evictions = int(sys.argv[8])
appnap_hits = int(sys.argv[9])
log_err = sys.argv[10].strip()
window = sys.argv[11]
strict = int(sys.argv[12])

GIB = float(1 << 30)
delta = max(0, agx_alloc - agx_inuse)
warnings = []
unknowns = []

wire_status = "OK"
if mem >= 51539607552 and wire > 0 and wire < 68719476736:
    wire_status = "WARN"
    warnings.append(f"vm.global_user_wire_limit ({wire/GIB:.1f} GiB) < 64.0 GiB on {mem/GIB:.0f} GiB Mac")

if agx_ok:
    agx_status = "OK"
    if delta > int(1.5 * GIB):
        agx_status = "WARN"
        warnings.append(f"AGX unwired delta {delta/GIB:.2f} GiB > 1.50 GiB (possible GPU eviction slow state)")
else:
    agx_status = "UNKNOWN"
    unknowns.append("AGXAccelerator ioreg counters unavailable")

if evictions == -2:
    unknowns.append(f"unified log query failed ({log_err or 'unknown error'})")
else:
    if evictions > 0:
        warnings.append(f"IOGPU logged {evictions} 'FAILED To Free' eviction(s) in {window}")
    if appnap_hits > 0:
        warnings.append(f"runningboardd logged {appnap_hits} Wine App Nap throttle(s) (cpu:Y) in {window}")

print("macos-health:")
print(f"  memory      : RAM={mem/GIB:.1f} GiB  vm.global_user_wire_limit={wire/GIB:.1f} GiB  vm.user_wire_limit={user_wire/GIB:.1f} GiB  [{wire_status}]")
if agx_ok:
    print(f"  AGX memory  : alloc={agx_alloc/GIB:.2f} GiB  in_use={agx_inuse/GIB:.2f} GiB  unwired_delta={delta/GIB:.2f} GiB  [{agx_status}]")
else:
    print(f"  AGX memory  : unavailable [UNKNOWN]")
print(f"  App Nap     : global NSAppSleepDisabled={global_appnap} (macbox_metal.so suppresses App Nap per-process unless MACBOX_NO_APPNAP=0)")
if evictions >= 0:
    ev_tag = "OK" if evictions == 0 else "WARN"
    an_tag = "OK" if appnap_hits == 0 else "WARN"
    print(f"  unified log : window={window}  IOGPU_FAILED_To_Free={evictions} [{ev_tag}]  wine_AppNap_cpuY={appnap_hits} [{an_tag}]")
elif evictions == -2:
    print(f"  unified log : query failed [UNKNOWN] ({log_err or 'log show returned non-zero'})")
else:
    print("  unified log : skipped (--no-log)")

if warnings or unknowns:
    for w in warnings:
        print(f"  WARNING: {w}", file=sys.stderr)
    for u in unknowns:
        print(f"  UNKNOWN: {u}", file=sys.stderr)
    print(f"  status      : {'WARN' if warnings else 'UNKNOWN'}")
    if strict:
        sys.exit(1)
else:
    print("  status      : HEALTHY")
PY
}

mode="check"
if [ "${1:-}" = "watch" ]; then
    mode="watch"
    shift
fi

window_mode="last"
window_val="15m"
no_log=0
strict=0

while [ $# -gt 0 ]; do
    case "$1" in
    --last) [ $# -ge 2 ] || usage; window_mode="last"; window_val="$2"; shift 2 ;;
    --start) [ $# -ge 2 ] || usage; window_mode="start"; window_val="$2"; shift 2 ;;
    --no-log) no_log=1; shift ;;
    --strict) strict=1; shift ;;
    --help|-h) usage ;;
    --) shift; break ;;
    *) echo "macos-health.sh: unknown option $1" >&2; usage ;;
    esac
done

if [ "$mode" = "watch" ]; then
    [ $# -ge 1 ] || usage
    start_ts=$(date "+%Y-%m-%d %H:%M:%S")
    peak_file=$(mktemp /tmp/macbox-health-peak.XXXXXX)
    echo "0 0 0 0" > "$peak_file"
    (
        while :; do
            raw=$(/usr/sbin/ioreg -r -c AGXAccelerator 2>/dev/null || true)
            al=$(printf '%s\n' "$raw" | sed -n 's/.*"Alloc system memory"=\([0-9]*\).*/\1/p' | head -n 1)
            iu=$(printf '%s\n' "$raw" | sed -n 's/.*"In use system memory"=\([0-9]*\).*/\1/p' | head -n 1)
            if [ -n "$al" ] && [ -n "$iu" ]; then
                dl=$((al > iu ? al - iu : 0))
                read -r p_dl p_al p_iu p_ok < "$peak_file" 2>/dev/null || { p_dl=0; p_al=0; p_iu=0; p_ok=0; }
                if [ "$p_ok" -eq 0 ] || [ "$dl" -ge "$p_dl" ]; then
                    echo "$dl $al $iu 1" > "$peak_file"
                fi
            fi
            sleep 5
        done
    ) &
    mon_pid=$!
    child_pid=""
    reported=0
    finish_watch() {
        [ "$reported" -eq 0 ] || return
        reported=1
        kill "$mon_pid" 2>/dev/null || true
        wait "$mon_pid" 2>/dev/null || true
        read -r _ p_al p_iu p_ok < "$peak_file" 2>/dev/null || { p_al=0; p_iu=0; p_ok=0; }
        rm -f "$peak_file"
        echo "" >&2
        hc=0
        run_check "start" "$start_ts" "$no_log" "$strict" "$p_al" "$p_iu" "$p_ok" || hc=$?
        if [ "$rc" -eq 0 ] && [ "$hc" -ne 0 ]; then
            rc=$hc
        fi
    }
    rc=0
    trap 'if [ -n "$child_pid" ]; then kill -INT "$child_pid" 2>/dev/null || true; wait "$child_pid" 2>/dev/null || rc=$?; fi; finish_watch; exit "$rc"' INT TERM
    "$@" &
    child_pid=$!
    wait "$child_pid" || rc=$?
    finish_watch
    exit "$rc"
else
    run_check "$window_mode" "$window_val" "$no_log" "$strict"
fi
