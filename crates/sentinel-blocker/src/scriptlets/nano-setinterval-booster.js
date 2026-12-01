// Implements nano-setInterval-booster (alias nano-sib) from uBlock Origin's wiki, Resources Library: "nano-setInterval-booster.js".
function sentinelSetIntervalBooster(needle, interval, ratio) {
    sentinelBoostTimer('setInterval', needle, interval, ratio);
}
