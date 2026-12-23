<script>
  import { onMount } from 'svelte';
  import {
    getAuthToken,
    getRemoteServer,
    setAuthToken,
    verifyAuthToken,
    clearAuthToken,
  } from '$lib/api.js';
  import Button from '$lib/components/ui/button.svelte';
  import ThemeDropdown from './ThemeDropdown.svelte';
  import { initializeTheme, handleClickOutside } from '$lib/themes/themeStore.svelte.js';
  import { Lock, KeyRound, AlertCircle, Loader2, LogIn } from '@lucide/svelte';

  let { onAuthenticated = () => {}, onOpenServers = () => {} } = $props();

  const remote = getRemoteServer();

  let token = $state('');
  let rememberToken = $state(true);
  let error = $state('');
  let isVerifying = $state(false);

  // Initialize theme on mount
  onMount(() => {
    initializeTheme();

    // Add click outside listener for theme dropdown
    document.addEventListener('click', handleClickOutside);
    return () => {
      document.removeEventListener('click', handleClickOutside);
    };
  });

  // Check if there's a stored token on mount
  $effect(() => {
    const storedToken = getAuthToken();
    if (storedToken) {
      token = storedToken;
    }
  });

  async function handleSubmit(event) {
    event.preventDefault();

    if (!token.trim()) {
      error = 'Please enter an API token';
      return;
    }

    isVerifying = true;
    error = '';

    try {
      // Temporarily set the token for verification; unchecking remember keeps it memory-only
      setAuthToken(token.trim(), rememberToken);

      const result = await verifyAuthToken();

      if (result.valid) {
        onAuthenticated();
      } else {
        // Keep a token that could not be checked, e.g. when the connection dropped
        if (result.rejected) clearAuthToken();
        error = result.error || 'Invalid token';
      }
    } catch (err) {
      error = err.message || 'Failed to verify token';
    } finally {
      isVerifying = false;
    }
  }
</script>

<div class="flex min-h-screen flex-col items-center justify-center bg-background p-4">
  <!-- Theme Toggle (Fixed Top-Right) -->
  <div class="fixed right-3 top-3 z-30">
    <ThemeDropdown
      buttonClass="flex h-6 items-center gap-1 px-1 text-muted-foreground transition-colors hover:bg-muted hover:text-foreground cursor-pointer"
    />
  </div>

  <div class="relative w-full max-w-md">
    <!-- Logo and Title -->
    <div class="mb-5 text-center">
      <!-- Logo Icon -->
      <div class="mb-3 inline-flex items-center justify-center">
        <img
          src="android-chrome-512x512.png"
          alt="Rustatio"
          width="56"
          height="56"
          class="object-contain"
        />
      </div>

      <h1 class="text-lg font-bold text-foreground">Rustatio</h1>
      <p class="mt-1 text-[0.6875rem] text-muted-foreground">
        BitTorrent ratio faker · self-hosted
      </p>
    </div>

    <!-- Auth Card -->
    <div class="overflow-hidden border border-border bg-card text-card-foreground">
      <!-- Card Header -->
      <div class="flex items-center gap-2.5 border-b border-border px-4 py-3">
        <span
          class="flex h-7 w-7 items-center justify-center border border-stat-ratio/40 bg-stat-ratio/10"
        >
          <Lock size={13} class="text-stat-ratio" />
        </span>
        <div>
          <h2 class="text-xs font-semibold text-foreground">Authentication required</h2>
          <p class="text-[0.6875rem] text-muted-foreground">Enter your API token to continue</p>
        </div>
      </div>

      <!-- Card Body -->
      <form onsubmit={handleSubmit} class="space-y-4 p-4">
        <div>
          <label for="api-token" class="mb-1 block text-[0.6875rem] text-muted-foreground">
            API token
          </label>
          <div class="relative">
            <div class="pointer-events-none absolute inset-y-0 left-0 flex items-center pl-2.5">
              <KeyRound size={13} class="text-muted-foreground" />
            </div>
            <input
              id="api-token"
              type="password"
              bind:value={token}
              placeholder="Enter your API token"
              autocomplete="current-password"
              class="h-9 w-full border border-input bg-background pl-8 pr-2.5 text-xs text-foreground placeholder:text-muted-foreground focus:border-ring focus:outline-none"
              disabled={isVerifying}
            />
          </div>
          <p class="mt-1.5 text-[0.6875rem] text-muted-foreground">
            This is the <code class="border border-border bg-muted px-1 py-px text-foreground">
              AUTH_TOKEN
            </code> environment variable set on the server.
          </p>
        </div>

        <div class="flex items-center gap-2">
          <input
            id="remember-token"
            type="checkbox"
            bind:checked={rememberToken}
            class="h-3.5 w-3.5 cursor-pointer"
            disabled={isVerifying}
          />
          <label
            for="remember-token"
            class="cursor-pointer select-none text-xs text-muted-foreground"
          >
            Remember this token
          </label>
        </div>

        {#if error}
          <div
            class="flex items-start gap-2.5 border border-stat-leecher/40 bg-stat-leecher/10 p-2.5"
          >
            <AlertCircle size={14} class="mt-0.5 flex-shrink-0 text-stat-leecher" />
            <p class="text-xs text-stat-leecher">{error}</p>
          </div>
        {/if}

        <Button type="submit" class="w-full" disabled={isVerifying}>
          {#if isVerifying}
            <Loader2 size={13} class="animate-spin" />
            Verifying…
          {:else}
            <LogIn size={13} />
            Connect
          {/if}
        </Button>
      </form>
    </div>

    <!-- Footer -->
    <div class="mt-5 text-center">
      {#if remote}
        <p class="mb-2 text-xs text-muted-foreground wrap-anywhere">
          Connecting to {remote.name} ({remote.url})
        </p>
        <Button size="sm" variant="secondary" onclick={onOpenServers}>Switch server</Button>
      {:else}
        <p class="text-[0.6875rem] text-muted-foreground">Running in self-hosted server mode</p>
      {/if}
    </div>
  </div>
</div>
