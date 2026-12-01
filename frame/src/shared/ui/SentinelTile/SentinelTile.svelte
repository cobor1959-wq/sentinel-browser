<script lang="ts">
  /** Sentinel's app icon itself, its own squircle and shadow included, the
   *  same in either theme. */
  let { size = 16 }: { size?: number } = $props();
</script>

<img
  class="zephium-tile"
  src="/zephium-icon.png"
  srcset="/zephium-icon.png 128w, /zephium-icon@2x.png 256w"
  sizes={`${size}px`}
  width={size}
  height={size}
  alt=""
  aria-hidden="true"
  draggable="false"
/>

<style>
  .zephium-tile {
    display: inline-block;
    flex: none;
    object-fit: contain;
  }
</style>
