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
  return (platform.startsWith('linux-') ? ['.deb','.rpm'] : ['.dmg','.app.tar.gz']).map(ext => prefix+ext);
}

export function updaterFiles(version) {
  return Object.fromEntries(Object.entries(targets).filter(([name]) => name.startsWith('windows-')).flatMap(([name,target]) => {
    const key = 'windows-'+target.split('-')[0];
    const prefix = `mijia-desktop-v${version}-${name}`;
    return [[key, prefix+'-setup.exe'], [key+'-portable', prefix+'-portable.zip']];
  }));
}
