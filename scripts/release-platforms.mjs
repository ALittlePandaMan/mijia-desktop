export const targets = Object.freeze({
  'windows-x64': 'x86_64-pc-windows-msvc',
  'windows-arm64': 'aarch64-pc-windows-msvc',
  'linux-x64': 'x86_64-unknown-linux-gnu',
  'linux-arm64': 'aarch64-unknown-linux-gnu',
  'macos-x64': 'x86_64-apple-darwin',
  'macos-arm64': 'aarch64-apple-darwin',
});

export function releaseFiles(version, platform) {
  if (!Object.hasOwn(targets, platform)) throw Error('Unsupported release platform.');
  const prefix = `mijia-desktop-v${version}-${platform}`;
  if (platform.startsWith('windows-')) {
    const files = ['setup.exe','portable.zip'].flatMap(name => [prefix+'-'+name, prefix+'-'+name+'.sig']);
    if (platform === 'windows-x64') files.push(prefix+'-telemetry-sources.zip');
    return files;
  }
  if (platform.startsWith('linux-')) {
    return ['.deb','.rpm'].flatMap(ext => [prefix+ext, prefix+ext+'.sig']);
  }
  return [prefix+'.dmg', prefix+'.app.tar.gz', prefix+'.app.tar.gz.sig'];
}

export function updaterFiles(version) {
  return Object.fromEntries(Object.entries(targets).flatMap(([name,target]) => {
    const cpu = target.split('-')[0];
    const prefix = `mijia-desktop-v${version}-${name}`;
    if (name.startsWith('windows-')) {
      return [['windows-'+cpu, prefix+'-setup.exe'], ['windows-'+cpu+'-portable', prefix+'-portable.zip']];
    }
    if (name.startsWith('linux-')) {
      return [['linux-'+cpu+'-deb', prefix+'.deb'], ['linux-'+cpu+'-rpm', prefix+'.rpm']];
    }
    return [['darwin-'+cpu, prefix+'.app.tar.gz']];
  }));
}
