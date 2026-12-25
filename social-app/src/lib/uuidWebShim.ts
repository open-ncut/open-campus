function v4(): string {
  return crypto.randomUUID()
}

const uuid = {v4}
export {v4}
export default uuid
