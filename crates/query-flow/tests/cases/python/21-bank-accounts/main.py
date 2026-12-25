from lab import source, sink
from accounts import Account, transfer


def main():
    payroll = Account("payroll", balance=500)
    savings = Account("savings", balance=100)

    transfer(payroll, savings, 50, memo=source())

    sink("payroll-statement", payroll.statement())
    sink("savings-memo", savings.entries[-1].memo)
    sink("savings-balance", f"balance: {savings.balance}")
    sink("fresh-account", Account("travel").statement())


main()
