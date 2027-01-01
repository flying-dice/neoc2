<script lang="ts">
  import type { Snippet } from "svelte";
  import LogoMark from "$lib/components/atoms/LogoMark.svelte";
  import Wordmark from "$lib/components/atoms/Wordmark.svelte";

  /** The dark banner of the original HeroBanner, with `children` where that has its nodes. */
  let { children }: { children?: Snippet } = $props();
</script>

<section data-testid="hero-banner" class="relative overflow-hidden rounded-2xl border border-white/10 bg-gradient-to-br from-[#241a5c] via-[#150f33] to-[#0a0820] p-6 text-white shadow-lg lg:p-8">
  <div class="pointer-events-none absolute -top-24 -right-16 size-96 rounded-full bg-fuchsia-600/25 blur-3xl"></div>
  <div class="pointer-events-none absolute -bottom-32 left-1/3 size-80 rounded-full bg-orange-500/15 blur-3xl"></div>
  <div class="relative flex flex-wrap items-center gap-6">
    <LogoMark class="size-16 drop-shadow-[0_0_24px_rgba(255,154,60,0.45)] sm:size-20" />
    <div class="min-w-0 flex-1 basis-56 space-y-2">
      <h1><Wordmark class="text-3xl lg:text-4xl" /></h1>
      <p class="max-w-xl text-sm text-white/70">Deploy Luau apps to this server, and see what runs: versions, releases, access, logs and test requests.</p>
    </div>
  </div>
  {#if children}<div class="relative mt-6 flex flex-wrap gap-2">{@render children()}</div>{/if}
</section>
