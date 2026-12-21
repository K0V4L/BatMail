export async function deleteLocalMessage(
  id: number,
  confirm: () => boolean,
  remove: (id: number) => Promise<void>,
): Promise<boolean> {
  if (!confirm()) return false;
  await remove(id);
  return true;
}
