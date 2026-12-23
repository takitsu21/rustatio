<script>
  import { onMount } from 'svelte';
  import Button from '$lib/components/ui/button.svelte';
  import { detectOS, getDownloadType } from '$lib/core/utils.js';
  import { Download, ChevronDown, ExternalLink } from '@lucide/svelte';
  import Github from './Github.svelte';
  import OSIcon from './OSIcon.svelte';

  const GITHUB_REPO = 'https://github.com/takitsu21/rustatio';

  let os = $state('unknown');
  let downloadType = $state('');
  let downloadUrl = $state('');
  let showDropdown = $state(false);
  let latestVersion = $state(null);
  let downloadOptions = $state([]);
  let versionPromise = null;

  onMount(async () => {
    os = detectOS();
    downloadType = getDownloadType(os);

    // Fetch latest version once and reuse it for the default URL and options
    latestVersion = await fetchLatestVersion();
    downloadUrl = getDirectDownloadUrl(os, downloadType, latestVersion);
    downloadOptions = getDownloadOptions(latestVersion);
  });

  function fetchLatestVersion() {
    if (!versionPromise) {
      versionPromise = (async () => {
        try {
          const response = await fetch(
            'https://api.github.com/repos/takitsu21/rustatio/releases/latest'
          );
          const data = await response.json();
          return data.tag_name; // Returns version like "v0.4.0"
        } catch (error) {
          console.error('Failed to fetch latest version:', error);
          return null;
        }
      })();
    }
    return versionPromise;
  }

  function getReleaseAssets(version) {
    if (!version) return null;
    const versionNumber = version.replace('v', '');
    const base = `${GITHUB_REPO}/releases/download/${version}`;
    return {
      windows: `${base}/Rustatio_${versionNumber}_x64-setup.exe`,
      windowsArm: `${base}/Rustatio_${versionNumber}_arm64-setup.exe`,
      portable: `${base}/Rustatio_${versionNumber}_x64-portable.zip`,
      portableArm: `${base}/Rustatio_${versionNumber}_arm64-portable.zip`,
      macos: `${base}/Rustatio_${versionNumber}_universal.dmg`,
      debian: `${base}/Rustatio_${versionNumber}_amd64.deb`,
      fedora: `${base}/Rustatio-${versionNumber}-1.x86_64.rpm`,
      fedoraArm: `${base}/Rustatio-${versionNumber}-1.aarch64.rpm`,
      linux: `${base}/Rustatio_${versionNumber}_amd64.AppImage`,
    };
  }

  function getDirectDownloadUrl(os, type, version) {
    const assets = getReleaseAssets(version);

    if (!assets) {
      // Fallback to releases page if we can't get version
      return `${GITHUB_REPO}/releases/latest`;
    }

    switch (os) {
      case 'windows':
        return assets.windows;
      case 'macos':
        return assets.macos;
      case 'linux':
        if (type === 'deb') {
          return assets.debian;
        } else if (type === 'rpm') {
          return assets.fedora;
        }
        return assets.linux;
      default:
        return `${GITHUB_REPO}/releases/latest`;
    }
  }

  function getDownloadFormat(os, type) {
    if (os === 'windows') {
      return '.exe';
    } else if (os === 'macos') {
      return '.dmg';
    } else if (os === 'linux') {
      if (type === 'deb') {
        return '.deb';
      } else if (type === 'rpm') {
        return '.rpm';
      }
      return 'AppImage';
    }
    return '';
  }

  function getOSForIcon(os, downloadType) {
    // Map OS and download type to the correct icon
    if (os === 'linux') {
      if (downloadType === 'deb') {
        return 'debian';
      } else if (downloadType === 'rpm') {
        return 'fedora';
      }
      return 'linux';
    }
    return os;
  }

  function getCurrentDownloadOS() {
    // Get the OS type for the current default download
    return getOSForIcon(os, downloadType);
  }

  function toggleDropdown() {
    showDropdown = !showDropdown;
  }

  function handleDownload() {
    window.location.href = downloadUrl;
  }

  function getDownloadOptions(version) {
    const assets = getReleaseAssets(version);
    if (!assets) return [];

    return [
      { label: 'Windows x64 (.exe)', os: 'windows', url: assets.windows },
      { label: 'Windows ARM64 (.exe)', os: 'windows', url: assets.windowsArm },
      { label: 'Windows x64 portable (.zip)', os: 'windows', url: assets.portable },
      { label: 'Windows ARM64 portable (.zip)', os: 'windows', url: assets.portableArm },
      { label: 'macOS (.dmg)', os: 'macos', url: assets.macos },
      { label: 'Debian/Ubuntu (.deb)', os: 'debian', url: assets.debian },
      { label: 'Fedora/RHEL x64 (.rpm)', os: 'fedora', url: assets.fedora },
      { label: 'Fedora/RHEL ARM64 (.rpm)', os: 'fedora', url: assets.fedoraArm },
      { label: 'Linux (AppImage)', os: 'linux', url: assets.linux },
    ];
  }
</script>

<div class="relative">
  <Button onclick={handleDownload} variant="outline" size="sm">
    {#snippet children()}
      <!-- OS Icon -->
      <OSIcon os={getCurrentDownloadOS()} size={14} />
      <Download size={13} />
      <span>({getDownloadFormat(os, downloadType)})</span>
      <button
        onclick={e => {
          e.stopPropagation();
          toggleDropdown();
        }}
        class="ml-1 hover:bg-foreground/10 rounded px-1 transition-colors"
        aria-label="Show download options"
      >
        <ChevronDown size={12} />
      </button>
    {/snippet}
  </Button>

  {#if showDropdown}
    <div
      class="absolute right-0 top-[calc(100%+0.25rem)] z-50 max-h-[26.25rem] min-w-[13.75rem] overflow-y-auto rounded-lg border border-border bg-popover shadow-lg animate-pop p-1 text-popover-foreground"
    >
      {#each downloadOptions.filter(opt => opt.url !== downloadUrl) as option (option.url)}
        <a
          href={option.url}
          download
          class="flex w-full items-center gap-3 bg-transparent px-2 py-1.5 text-card-foreground no-underline transition-colors hover:bg-muted cursor-pointer"
          onclick={() => {
            showDropdown = false;
          }}
        >
          <OSIcon os={option.os} size={16} class="flex-shrink-0 opacity-80" />
          <span class="flex-1 text-left text-sm font-medium">{option.label}</span>
          <Download size={14} />
        </a>
      {/each}
      <div class="border-t border-border/50 mt-1 pt-1">
        <a
          href={GITHUB_REPO}
          target="_blank"
          rel="noopener noreferrer"
          class="flex w-full items-center gap-3 bg-transparent px-2 py-1.5 text-card-foreground no-underline transition-colors hover:bg-muted cursor-pointer"
          onclick={() => {
            showDropdown = false;
          }}
        >
          <Github size={18} class="opacity-80" />
          <span class="flex-1 text-left text-sm font-medium">View on GitHub</span>
          <ExternalLink size={14} />
        </a>
      </div>
    </div>
  {/if}
</div>

<style>
  /* Close dropdown when clicking outside */
  :global(body) {
    cursor: default;
  }
</style>
