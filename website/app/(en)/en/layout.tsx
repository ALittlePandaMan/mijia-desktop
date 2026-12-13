import type { Metadata } from 'next';
import DocumentShell, { sharedIconsMetadata } from '../../document-shell';

export const metadata: Metadata = sharedIconsMetadata;

export default function EnRootLayout({ children }: Readonly<{ children: React.ReactNode }>) {
  return <DocumentShell lang="en">{children}</DocumentShell>;
}
