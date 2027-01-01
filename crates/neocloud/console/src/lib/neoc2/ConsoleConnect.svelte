<script lang="ts">
  import { IconKey, IconLock } from "@tabler/icons-svelte-runes";
  import { Button } from "$lib/components/ui/button";
  import * as Card from "$lib/components/ui/card";
  import { Input } from "$lib/components/ui/input";
  import { Label } from "$lib/components/ui/label";
  import Failure from "$lib/components/atoms/Failure.svelte";
  import SettingsDialog from "$lib/components/organisms/SettingsDialog.svelte";
  import { resetSettings, settings, updateSettings } from "$lib/data/settings.svelte";
  import ConsoleHero from "./ConsoleHero.svelte";

  /** Asks for the server's token. It is only kept in memory, and nothing is read from the server before. */
  let { connecting, problem, isPrivate = window.isSecureContext, onconnect, oncancel }: {
    connecting: boolean;
    problem: string | null;
    /** Whether others on the way can't read what this page sends. */
    isPrivate?: boolean;
    onconnect: (token: string) => void;
    oncancel: () => void;
  } = $props();

  let token = $state("");

  function submit(event: SubmitEvent) {
    event.preventDefault();
    if (token.trim() && !connecting) onconnect(token.trim());
  }
</script>

<main data-testid="connect-page" class="mx-auto flex min-h-svh w-full max-w-2xl flex-col justify-center gap-6 px-4 py-8">
  <ConsoleHero />
  <Card.Root>
    <Card.Header>
      <Card.Title class="flex items-center gap-2 text-base"><IconKey class="size-4" /><h2>Connect to this server</h2></Card.Title>
      <Card.Description>Enter the value of <code>NEOCLOUD_API_TOKEN</code> that the server was started with.</Card.Description>
      <Card.Action><SettingsDialog {settings} onchange={updateSettings} onreset={resetSettings} /></Card.Action>
    </Card.Header>
    <Card.Content>
      <!-- The field has no name, so that the token can't get into a URL. -->
      <form data-testid="connect-form" class="grid gap-4" onsubmit={submit}>
        <div class="grid gap-2">
          <Label for="connect-token">API token</Label>
          <Input id="connect-token" data-testid="connect-token" type="password" autocomplete="off" spellcheck={false} autocapitalize="off" required
            bind:value={token} disabled={connecting} aria-describedby="connect-hint" aria-invalid={problem ? true : undefined} />
          <p id="connect-hint" class="flex items-start gap-1.5 text-xs text-muted-foreground">
            <IconLock class="mt-px size-3.5 shrink-0" />Kept in this tab's memory only. Reloading the page or disconnecting forgets it.
          </p>
        </div>
        {#if !isPrivate}
          <p data-testid="connect-insecure" class="rounded-md border border-amber-500/30 bg-amber-500/5 px-3 py-2 text-sm text-amber-800 dark:text-amber-300">
            This page has no HTTPS, so others on the network can read the token on its way to the server.
          </p>
        {/if}
        <Failure error={problem} testid="connect-error" />
        <div class="flex justify-end gap-2">
          {#if connecting}<Button data-testid="connect-cancel" variant="outline" onclick={oncancel}>Cancel</Button>{/if}
          <Button data-testid="connect-submit" type="submit" disabled={connecting || !token.trim()}>{connecting ? "Connecting…" : "Connect"}</Button>
        </div>
      </form>
    </Card.Content>
  </Card.Root>
</main>
