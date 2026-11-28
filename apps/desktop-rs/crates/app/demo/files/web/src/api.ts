export interface Order {
  id: number;
  total: number;
  paid: boolean;
  placedAt: number;
}

type Query = { since?: Date; limit?: number };

const BASE = import.meta.env.VITE_API_URL ?? "http://127.0.0.1:8081";

export async function fetchOrders({ since, limit = 20 }: Query = {}): Promise<Order[]> {
  const params = new URLSearchParams({ limit: String(limit) });

  if (since) {
    params.set("since", since.toISOString());
  }

  const response = await fetch(`${BASE}/orders?${params}`);

  if (!response.ok) {
    throw new Error(`orders: ${response.status} ${response.statusText}`);
  }

  return (await response.json()) as Order[];
}
