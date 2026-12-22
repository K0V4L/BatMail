/** `id` may also be several ids, confirmed together. */
export async function deleteLocalMessage<T = number>(
  id: T,
  confirm: () => boolean,
  remove: (id: T) => Promise<void>,
): Promise<boolean> {
  if (!confirm()) return false;
  await remove(id);
  return true;
}
