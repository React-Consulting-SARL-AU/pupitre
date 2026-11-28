package studio.shop.billing;

import java.math.BigDecimal;
import java.time.LocalDate;
import java.util.List;

/** An invoice as the accountant receives it. */
public final class Invoice {
    private static final BigDecimal VAT = new BigDecimal("0.20");

    private final String number;
    private final LocalDate issuedOn;
    private final List<BigDecimal> lines;

    public Invoice(String number, LocalDate issuedOn, List<BigDecimal> lines) {
        this.number = number;
        this.issuedOn = issuedOn;
        this.lines = List.copyOf(lines);
    }

    public BigDecimal total() {
        BigDecimal net = lines.stream().reduce(BigDecimal.ZERO, BigDecimal::add);
        return net.add(net.multiply(VAT));
    }

    @Override
    public String toString() {
        return "Invoice " + number + " of " + issuedOn + ": " + total();
    }
}
