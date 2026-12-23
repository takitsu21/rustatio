// Known VPN provider patterns for detection
const VPN_PROVIDERS = [
  ['proton', 'ProtonVPN'],
  ['mullvad', 'Mullvad'],
  ['nordvpn', 'NordVPN'],
  ['nord', 'NordVPN'],
  ['expressvpn', 'ExpressVPN'],
  ['express', 'ExpressVPN'],
  ['surfshark', 'Surfshark'],
  ['private internet access', 'Private Internet Access'],
  ['pia', 'Private Internet Access'],
  ['windscribe', 'Windscribe'],
  ['cyberghost', 'CyberGhost'],
  ['ipvanish', 'IPVanish'],
  ['tunnelbear', 'TunnelBear'],
  ['hotspot shield', 'Hotspot Shield'],
  ['vyprvpn', 'VyprVPN'],
  ['hide.me', 'Hide.me'],
  ['perfect privacy', 'Perfect Privacy'],
  ['airvpn', 'AirVPN'],
  ['privatevpn', 'PrivateVPN'],
  ['torguard', 'TorGuard'],
  ['ivpn', 'IVPN'],
  ['ovpn', 'OVPN'],
  ['m247', 'M247 (VPN Infrastructure)'],
  ['datacamp', 'Datacamp (VPN/Proxy)'],
  ['hostwinds', 'Hostwinds (VPN/VPS)'],
  ['choopa', 'Choopa/Vultr (VPN/VPS)'],
  ['linode', 'Linode (VPN/VPS)'],
  ['digitalocean', 'DigitalOcean (VPN/VPS)'],
];

// Detect VPN provider from organization string
function detectVpnProvider(org) {
  if (!org) return null;
  const orgLower = org.toLowerCase();
  for (const [pattern, provider] of VPN_PROVIDERS) {
    if (orgLower.includes(pattern)) {
      return provider;
    }
  }
  return null;
}

/**
 * Network status from an ip-api.com, ipinfo.io or ipify.org reply, or null when it has no IP.
 */
export function networkStatusFromLookup(data) {
  const ip = data?.query || data?.ip;
  if (!ip) return null;
  const org = data.isp || data.org || null;
  const vpnProvider = detectVpnProvider(org);
  return {
    ip,
    country: data.countryCode || data.country || null,
    city: data.city || null,
    org,
    is_vpn: !!vpnProvider,
    vpn_provider: vpnProvider,
    detection_method: 'heuristic',
  };
}

export function getForwardedPort(status) {
  return status?.forwarded_port ?? status?.forwardedPort ?? null;
}

export function getPeerListenerPort(status) {
  return status?.peer_listener_port ?? status?.peerListenerPort ?? null;
}

export function getPeerListenerError(status) {
  return status?.peer_listener_error ?? status?.peerListenerError ?? null;
}

export function isNetworkConfigured(status) {
  return status?.configured !== false;
}

/**
 * Mask IP address for privacy (show first and last octets).
 */
export function maskIp(ip) {
  if (!ip) return '---';
  const parts = ip.split('.');
  if (parts.length === 4) {
    return `${parts[0]}.***.***.${parts[3]}`;
  }
  return ip.substring(0, 8) + '...';
}

/**
 * Compact network label for the transfer rail.
 */
export function getNetworkLabel(status) {
  if (!status) return null;
  if (!isNetworkConfigured(status)) {
    return { label: 'No VPN configured', tone: 'ratio' };
  }
  if (status.is_vpn) {
    return { label: status.organization || 'VPN active', tone: 'upload' };
  }
  return { label: 'No VPN', tone: 'ratio' };
}

/**
 * Proxy badge data for the transfer rail, or null when no proxy is active.
 */
export function getProxyStatus(status) {
  const enabled = status?.proxy_enabled ?? status?.proxyEnabled ?? false;
  const url = status?.proxy_url ?? status?.proxyUrl ?? '';
  if (!enabled || !url) return null;
  return {
    url,
    address: String(url).replace(/^[a-zA-Z0-9]+:\/\//, ''),
  };
}
