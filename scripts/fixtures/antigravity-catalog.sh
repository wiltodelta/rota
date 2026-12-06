#!/bin/zsh
# Synthetic, quota-free agy metadata, shared by catalog and rendered UI checks.
set -eu
if [[ "$1" == --version ]]; then printf 'agy fixture\n'; exit 0; fi
if [[ -f "${0:h}/catalog-unavailable" ]]; then exit 7; fi
if [[ "$1" == models ]]; then
    printf 'model-a-low\tModel A (Low)\nmodel-a-high\tModel A (High)\nmodel-a-xhigh\tModel A (XHigh)\nfixed-medium\tFixed (Medium)\norchestrator-carbon\tOrchestrator (Carbon)\n'
    exit 0
fi
[[ "$1" == -p && ( "$2" == /model || "$2" == /effort ) ]] || exit 9
# The UI check can hold the first metadata reply to render the loading state.
if [[ -p "${0:h}/catalog-ready" ]]; then
    IFS= read -r signal < "${0:h}/catalog-ready"
    /bin/rm "${0:h}/catalog-ready"
fi
command="$2"
model=''
effort=''
while (( $# )); do
    if [[ "$1" == --model ]]; then shift; model="$1"; fi
    if [[ "$1" == --effort ]]; then shift; effort="$1"; fi
    shift
done
if [[ "$command" == /model ]]; then
    if [[ "$model" == fixed ]]; then
        printf '%s' '{"status":"SUCCESS","command":{"name":"model","data":{"id":"fixed-medium","label":"Fixed (Medium)","effort":"medium"}}}'
    elif [[ "$model" == orchestrator-carbon ]]; then
        printf '%s' '{"status":"SUCCESS","command":{"name":"model","data":{"id":"orchestrator-carbon","label":"Orchestrator (Carbon)"}}}'
    elif [[ "$effort" == xhigh ]]; then
        printf '%s' '{"status":"SUCCESS","command":{"name":"model","data":{"id":"model-a-xhigh","label":"Model A (XHigh)","effort":"xhigh"}}}'
    else
        printf '%s' '{"status":"SUCCESS","command":{"name":"model","data":{"id":"model-a-high","label":"Model A (High)","effort":"high"}}}'
    fi
elif [[ "$model" == fixed || "$model" == orchestrator-carbon ]]; then
    printf '%s' '{"status":"SUCCESS","command":{"name":"effort","data":{"adjustable":false}}}'
else
    printf '%s' '{"status":"SUCCESS","command":{"name":"effort","data":{"adjustable":true,"current":"high","available":["low","high","xhigh"]}}}'
fi
