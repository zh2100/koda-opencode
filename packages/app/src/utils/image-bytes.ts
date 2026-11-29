export function imageBytes(data: string) {
  const binary = atob(data)
  const bytes = new Uint8Array(binary.length)
  // Uint8Array.from iterates the string and invokes a callback for every byte of large receipts.
  for (let index = 0; index < binary.length; index++) bytes[index] = binary.charCodeAt(index)
  return bytes
}
