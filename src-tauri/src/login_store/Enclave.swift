import CryptoKit
import Foundation

// The only persistent material is a public point and an opaque, device-bound
// Secure Enclave representation. No Keychain item or exportable private key.
@_cdecl("mijia_login_key")
public func mijiaLoginKey(
    _ handle: UnsafeMutablePointer<UInt8>, _ length: Int, _ capacity: Int,
    _ output: UnsafeMutablePointer<UInt8>
) -> Int {
    guard SecureEnclave.isAvailable, length >= 0, length <= capacity else { return 0 }
    return autoreleasepool {
        do {
            let device: SecureEnclave.P256.KeyAgreement.PrivateKey
            let peer: P256.KeyAgreement.PublicKey
            let size: Int
            if length == 0 {
                // CryptoKit defaults to AfterFirstUnlockThisDeviceOnly. Check
                // that reopening works before offering persistent sign-in.
                let representation = try SecureEnclave.P256.KeyAgreement.PrivateKey().dataRepresentation
                device = try SecureEnclave.P256.KeyAgreement.PrivateKey(dataRepresentation: representation)
                peer = P256.KeyAgreement.PrivateKey().publicKey
                let encoded = peer.x963Representation + representation
                guard encoded.count <= capacity else { return 0 }
                encoded.copyBytes(to: handle, count: encoded.count)
                size = encoded.count
            } else {
                guard length > 65 else { return 0 }
                peer = try P256.KeyAgreement.PublicKey(x963Representation: Data(bytes: handle, count: 65))
                device = try SecureEnclave.P256.KeyAgreement.PrivateKey(
                    dataRepresentation: Data(bytes: handle + 65, count: length - 65))
                size = length
            }
            let secret = try device.sharedSecretFromKeyAgreement(with: peer)
            let key = secret.hkdfDerivedSymmetricKey(using: SHA256.self,
                salt: Data("io.mijiadesktop.client.login.v1".utf8),
                sharedInfo: peer.x963Representation, outputByteCount: 32)
            key.withUnsafeBytes { bytes in
                UnsafeMutableRawBufferPointer(start: output, count: 32).copyMemory(from: bytes)
            }
            return size
        } catch {
            return 0
        }
    }
}

@_cdecl("mijia_enclave_available")
public func mijiaEnclaveAvailable() -> Int {
    SecureEnclave.isAvailable ? 1 : 0
}
