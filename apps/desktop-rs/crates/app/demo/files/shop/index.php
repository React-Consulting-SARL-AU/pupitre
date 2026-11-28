<?php

declare(strict_types=1);

namespace Shop;

use PDO;

final class Catalogue
{
    private const PAGE = 24;

    public function __construct(private PDO $db)
    {
    }

    /** @return array<int, array{id: int, name: string, price: float}> */
    public function page(int $number = 1): array
    {
        $statement = $this->db->prepare('SELECT id, name, price FROM products LIMIT :limit OFFSET :offset');
        $statement->bindValue(':limit', self::PAGE, PDO::PARAM_INT);
        $statement->bindValue(':offset', ($number - 1) * self::PAGE, PDO::PARAM_INT);
        $statement->execute();

        return $statement->fetchAll(PDO::FETCH_ASSOC) ?: [];
    }
}

$catalogue = new Catalogue(new PDO(getenv('DATABASE_URL') ?: 'mysql:host=127.0.0.1;dbname=shop'));

foreach ($catalogue->page((int) ($_GET['page'] ?? 1)) as $product) {
    echo "<li>{$product['name']} — " . number_format($product['price'], 2) . " €</li>\n";
}
