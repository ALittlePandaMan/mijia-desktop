// Only WebView2 supplies the shared-buffer transport used by the FFmpeg worker.
interface DecoderBridge extends EventTarget {
 releaseBuffer(buffer:ArrayBuffer):void;
}

export function decoderBridge():DecoderBridge|undefined {
 return (globalThis as typeof globalThis & {chrome?:{webview?:DecoderBridge}}).chrome?.webview;
}
