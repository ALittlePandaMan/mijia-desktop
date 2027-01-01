// The original icon name is already a 64-character digest. Keep only the
// bundler's content hash in URLs, with identical names in both asset roots.
export function assetFileNames(asset:{names:readonly string[]}):string {
  return asset.names.some(name=>/^[0-9a-f]{64}\.(svg|png|webp)$/.test(name))
    ? 'assets/icon-[hash:16][extname]'
    : 'assets/[name]-[hash][extname]';
}
