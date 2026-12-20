export const MAX_ATTACHMENT_BYTES = 15 * 1024 * 1024;
export const MAX_ATTACHMENTS = 1024;

export function withinAttachmentLimit(files: readonly Pick<File, "size">[]): boolean {
  return files.length <= MAX_ATTACHMENTS && files.reduce((total, file) => total + file.size, 0) <= MAX_ATTACHMENT_BYTES;
}

export async function encodeAttachment(file: File): Promise<{ filename: string; content_type: string; content_base64: string }> {
  const bytes = new Uint8Array(await file.arrayBuffer());
  let binary = "";
  for (let i = 0; i < bytes.length; i += 32768) binary += String.fromCharCode(...bytes.subarray(i, i + 32768));
  return { filename: file.name, content_type: file.type || "application/octet-stream", content_base64: btoa(binary) };
}
