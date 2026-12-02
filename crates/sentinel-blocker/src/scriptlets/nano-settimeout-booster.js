// Implements nano-setTimeout-booster (alias nano-stb) from uBlock Origin's wiki, Resources Library: "nano-setTimeout-booster.js".
function sentinelSetTimeoutBooster(needle, delay, ratio) {
    sentinelBoostTimer('setTimeout', needle, delay, ratio);
}
