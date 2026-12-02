<script module lang="ts">
  /** Whether a name is Sentinel itself, which has no site mark to borrow. */
  export const isSentinel = (name: string) => /^sentinel\b/iu.test(name.trim());
</script>

<script lang="ts">
  import SentinelTile from "$shared/ui/SentinelTile";

  let { size = 16 }: { size?: number } = $props();
</script>

<SentinelTile {size} />
