import assert from 'node:assert/strict';
import test from 'node:test';

import {
  getForwardedPort,
  getNetworkLabel,
  getPeerListenerError,
  getPeerListenerPort,
  getProxyStatus,
  isNetworkConfigured,
  maskIp,
  networkStatusFromLookup,
} from './network.js';

test('network getters support snake_case and camelCase payloads', () => {
  assert.equal(getForwardedPort({ forwarded_port: 51413 }), 51413);
  assert.equal(getForwardedPort({ forwardedPort: 51413 }), 51413);
  assert.equal(getPeerListenerPort({ peer_listener_port: 6881 }), 6881);
  assert.equal(getPeerListenerPort({ peerListenerPort: 6881 }), 6881);
  assert.equal(getPeerListenerError({ peer_listener_error: 'bind failed' }), 'bind failed');
  assert.equal(getPeerListenerError({ peerListenerError: 'bind failed' }), 'bind failed');
});

test('isNetworkConfigured treats only explicit false as unconfigured', () => {
  assert.equal(isNetworkConfigured({ configured: false }), false);
  assert.equal(isNetworkConfigured({ configured: true }), true);
  assert.equal(isNetworkConfigured({}), true);
  assert.equal(isNetworkConfigured(null), true);
});

test('maskIp hides middle octets and truncates other formats', () => {
  assert.equal(maskIp('149.34.12.215'), '149.***.***.215');
  assert.equal(maskIp('2001:db8::1'), '2001:db8...');
  assert.equal(maskIp(''), '---');
});

test('getNetworkLabel maps VPN states to rail labels', () => {
  assert.deepEqual(getNetworkLabel({ configured: false }), {
    label: 'No VPN configured',
    tone: 'ratio',
  });
  assert.deepEqual(getNetworkLabel({ is_vpn: true, organization: 'Datacamp' }), {
    label: 'Datacamp',
    tone: 'upload',
  });
  assert.deepEqual(getNetworkLabel({ is_vpn: true }), { label: 'VPN active', tone: 'upload' });
  assert.deepEqual(getNetworkLabel({ is_vpn: false }), { label: 'No VPN', tone: 'ratio' });
  assert.equal(getNetworkLabel(null), null);
});

test('getProxyStatus returns null when no proxy is active', () => {
  assert.equal(getProxyStatus(null), null);
  assert.equal(getProxyStatus({}), null);
  assert.equal(getProxyStatus({ proxy_enabled: false, proxy_url: 'http://proxy:1' }), null);
  assert.equal(getProxyStatus({ proxy_enabled: true }), null);
});

test('getProxyStatus reads snake_case and camelCase payloads', () => {
  assert.deepEqual(getProxyStatus({ proxy_enabled: true, proxy_url: 'socks5h://127.0.0.1:1080' }), {
    url: 'socks5h://127.0.0.1:1080',
    address: '127.0.0.1:1080',
  });
  assert.deepEqual(getProxyStatus({ proxyEnabled: true, proxyUrl: 'http://proxy:8080' }), {
    url: 'http://proxy:8080',
    address: 'proxy:8080',
  });
});

test('networkStatusFromLookup reads every IP service reply', () => {
  assert.deepEqual(
    networkStatusFromLookup({
      query: '203.0.113.7',
      countryCode: 'CH',
      country: 'Switzerland',
      city: 'Zurich',
      isp: 'Proton AG',
    }),
    {
      ip: '203.0.113.7',
      country: 'CH',
      city: 'Zurich',
      org: 'Proton AG',
      is_vpn: true,
      vpn_provider: 'ProtonVPN',
      detection_method: 'heuristic',
    }
  );
  const ipinfo = networkStatusFromLookup({ ip: '203.0.113.8', country: 'FR', org: 'AS1 Home ISP' });
  assert.equal(ipinfo.country, 'FR');
  assert.equal(ipinfo.is_vpn, false);
  assert.equal(networkStatusFromLookup({ ip: '203.0.113.9' }).org, null);
  assert.equal(networkStatusFromLookup({ status: 'fail' }), null);
});
