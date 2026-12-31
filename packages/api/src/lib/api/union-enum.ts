import { t } from "elysia"

// `t.UnionEnum` defaults to its first value, which Elysia writes into a request that omits the field.
export const unionEnum: typeof t.UnionEnum = (values, options = {}) => {
  const schema = t.UnionEnum(values, options)

  if (!("default" in options)) {
    Reflect.deleteProperty(schema, "default")
  }

  return schema
}
