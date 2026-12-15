export function updateAction({ server, installable, phase, installed }) {
  if (phase) return 'progress';
  if (installed || (server && !installable)) return 'details';
  return 'install';
}

export function serverUpdate(status) {
  if (!status.latest) return null;
  return {
    version: status.latest,
    currentVersion: status.current,
    docker: status.deployment === 'docker',
    installable: status.deployment === 'standalone' && status.installable === true,
  };
}

export async function desktopUpdate(previous, check) {
  const next = await check({ timeout: 15000 });
  await previous?.close().catch(reason => console.error('Failed to release update:', reason));
  return next;
}

export async function installUpdate(update, relaunch, report) {
  let total;
  let received = 0;
  report('Downloading');
  await update.downloadAndInstall(
    ({ event, data }) => {
      if (event === 'Started') {
        total = data.contentLength;
      } else if (event === 'Progress') {
        received += data.chunkLength;
        const percent = total ? Math.min(100, Math.floor((received * 100) / total)) : undefined;
        report('Downloading', { received, total, percent });
      } else if (event === 'Finished') {
        report('Installing');
      }
    },
    { timeout: 300000 }
  );
  report('Restarting');
  await relaunch();
}
