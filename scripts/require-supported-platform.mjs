// Linux builds do not compile yet, so stop before Cargo with a clear note.
if (process.platform === "linux") {
  console.error(
    "Sentinel isn't available on Linux yet. It is built for macOS.",
  );
  process.exit(1);
}
