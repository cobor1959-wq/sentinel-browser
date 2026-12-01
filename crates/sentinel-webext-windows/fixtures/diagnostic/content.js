document.documentElement.dataset.sentinelExtension = chrome.runtime.id;
chrome.runtime.sendMessage({op: "ping"}).then(result => {
  document.documentElement.dataset.sentinelWorker = JSON.stringify(result);
}).catch(error => {
  document.documentElement.dataset.sentinelWorkerError = String(error);
});
