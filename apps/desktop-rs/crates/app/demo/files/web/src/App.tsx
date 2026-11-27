import { useEffect, useState } from "react";
import { fetchOrders, type Order } from "./api";

const REFRESH_MS = 30_000;

/** The shop's back office: today's orders, newest first. */
export function App({ title }: { title: string }) {
  const [orders, setOrders] = useState<Order[]>([]);
  const [failed, setFailed] = useState<string | null>(null);

  useEffect(() => {
    let alive = true;

    async function load(): Promise<void> {
      try {
        const fresh = await fetchOrders({ since: new Date(), limit: 50 });

        if (alive) {
          setOrders(fresh.sort((a, b) => b.placedAt - a.placedAt));
        }
      } catch (error) {
        setFailed(error instanceof Error ? error.message : String(error));
      }
    }

    load();
    const timer = setInterval(load, REFRESH_MS);

    return () => {
      alive = false;
      clearInterval(timer);
    };
  }, []);

  return (
    <main className="orders">
      <h1>{title}</h1>
      {failed ? <p role="alert">{failed}</p> : null}
      <ul>
        {orders.map((order) => (
          <li key={order.id} data-paid={order.paid}>
            #{order.id} — {order.total.toFixed(2)} €
          </li>
        ))}
      </ul>
    </main>
  );
}
