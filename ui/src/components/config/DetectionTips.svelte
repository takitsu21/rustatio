<script>
  import {
    ChartPie,
    Clock,
    Dices,
    Gauge,
    Hash,
    ShieldCheck,
    Timer,
    TrendingUp,
  } from '@lucide/svelte';
  import { groupTips } from '$lib/tips.js';

  const tips = [
    {
      title: 'Use a VPN',
      description:
        'Always use a VPN to hide your real IP. Trackers can correlate your IP with multiple torrents and detect anomalies.',
      importance: 'critical',
      icon: ShieldCheck,
    },
    {
      title: 'Match Your History',
      description:
        "If you've always used qBittorrent, don't suddenly switch to uTorrent. Stick with the client you've historically used.",
      importance: 'high',
      icon: Clock,
    },
    {
      title: 'Realistic Rates',
      description:
        "Don't set upload rates higher than your actual internet connection supports. A 10 Mbps connection shouldn't seed at 50 MB/s.",
      importance: 'high',
      icon: Gauge,
    },
    {
      title: 'Enable Randomization',
      description:
        'Real torrent transfers have variable speeds. Static rates are a red flag. Always enable rate randomization.',
      importance: 'high',
      icon: Dices,
    },
    {
      title: 'Use Progressive Rates',
      description:
        'Real peers discover each other gradually. Starting at full speed is unnatural. Enable progressive rate adjustment.',
      importance: 'high',
      icon: TrendingUp,
    },
    {
      title: 'Avoid Round Numbers',
      description:
        'Rates like exactly 100 KB/s or 50 KB/s look suspicious. The randomization feature helps avoid this, but consider setting base rates like 47 or 103 KB/s.',
      importance: 'medium',
      icon: Hash,
    },
    {
      title: 'Match Completion State',
      description:
        'If faking a download, set completion percent appropriately. Reporting 0% downloaded while uploading lots is suspicious.',
      importance: 'medium',
      icon: ChartPie,
    },
    {
      title: "Don't Overdo It",
      description:
        'Building ratio slowly over time is safer than hitting 10x ratio in a day. Set stop conditions to limit your session ratio.',
      importance: 'medium',
      icon: Timer,
    },
  ];
  const groups = groupTips(tips);
</script>

<div class="tips space-y-4 text-xs">
  <header class="space-y-1">
    <h3 class="font-semibold text-foreground">Detection tips</h3>
    <p class="text-[0.6875rem] leading-relaxed text-muted-foreground">
      Practical habits for reducing detection risk on private trackers.
    </p>
  </header>

  {#each groups as group (group.id)}
    <section class="group {group.id} space-y-2" aria-labelledby={`tips-${group.id}`}>
      <h4 id={`tips-${group.id}`} class="flex items-center gap-2 text-xs font-semibold">
        {group.title}
        <span class="count">{group.items.length}</span>
      </h4>
      <div class="grid gap-2">
        {#each group.items as tip (tip.title)}
          {@const Icon = tip.icon}
          <article class="tip">
            <span class="icon" aria-hidden="true"><Icon size={16} /></span>
            <div class="min-w-0">
              <h5 class="font-semibold text-foreground">{tip.title}</h5>
              <p class="mt-1 text-[0.6875rem] leading-relaxed text-muted-foreground">
                {tip.description}
              </p>
            </div>
          </article>
        {/each}
      </div>
    </section>
  {/each}
</div>

<style>
  .group {
    --tone: var(--color-muted-foreground);
  }
  .critical {
    --tone: var(--color-destructive);
  }
  .high {
    --tone: var(--color-stat-ratio);
  }
  .medium {
    --tone: var(--color-stat-download);
  }
  h4 {
    color: var(--tone);
  }
  .count {
    padding: 1px 5px;
    border: 1px solid var(--color-border);
    border-radius: 3px;
    background: var(--color-muted);
    color: var(--color-muted-foreground);
    font-size: 0.625rem;
    font-weight: 600;
  }
  .tip {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    padding: 12px;
    border: 1px solid var(--color-border);
    border-radius: 6px;
    background: var(--color-background);
  }
  .icon {
    display: flex;
    flex-shrink: 0;
    align-items: center;
    justify-content: center;
    width: 28px;
    height: 28px;
    border: 1px solid color-mix(in srgb, var(--tone) 35%, var(--color-border));
    border-radius: 5px;
    background: color-mix(in srgb, var(--tone) 10%, var(--color-background));
    color: var(--tone);
  }
  h5 {
    line-height: 1.45;
  }
</style>
