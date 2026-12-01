<script lang="ts">
  /** Sentinel's app icon itself, its own squircle and shadow included, the
   *  same in either theme. */
  let { size = 16 }: { size?: number } = $props();
</script>

<img
  class="sentinel-tile"
  src="/sentinel-icon.png"
  srcset="/sentinel-icon.png 128w, /sentinel-icon@2x.png 256w"
  sizes={`${size}px`}
  width={size}
  height={size}
  alt=""
  aria-hidden="true"
  draggable="false"
/>

<style>
  .sentinel-tile {
    display: inline-block;
    flex: none;
    object-fit: contain;
  }
</style>
