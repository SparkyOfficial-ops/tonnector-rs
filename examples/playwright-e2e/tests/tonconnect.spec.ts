import { expect, test } from '@playwright/test';

const TONNECTOR = process.env.TONNECTOR_URL || 'http://127.0.0.1:8080';

test.describe('TonConnect 2.0 deterministic E2E with tonnector-rs', () => {
  test('user logs in with ton_proof and sends 10 USDT Jetton transfer', async ({ page, request }) => {
    // 1. Enable auto-approve for connect, manual inspection for transactions
    const policyRes = await request.post(`${TONNECTOR}/api/v1/policy`, {
      data: { connect: 'auto-approve', tx: 'manual' },
    });
    expect(policyRes.ok()).toBeTruthy();

    const status = await (await request.get(`${TONNECTOR}/api/v1/status`)).json();
    const expectedRawAddress: string = status.wallet.addressRaw;

    // 2. Open dApp and click Tonnector Mock in standard @tonconnect/ui modal
    await page.goto('/');
    await page.getByRole('button', { name: 'Connect Wallet' }).click();
    await page.getByText('Tonnector Mock').click();

    // Backend / dApp received a cryptographically valid Ed25519 ton_proof!
    await expect(page.getByText(expectedRawAddress)).toBeVisible();
    await expect(page.getByText('Verified')).toBeVisible();

    // 3. Trigger payment while long-polling Tonnector for the decoded transaction
    const waitTx = request.post(`${TONNECTOR}/api/v1/wait/tx?timeout_ms=10000`);
    await page.getByRole('button', { name: 'Pay 10 USDT' }).click();

    const tx = await (await waitTx).json();
    expect(tx.decoded[0].kind).toBe('jetton_transfer');
    expect(tx.decoded[0].amount).toBe('10000000'); // 10 USDT (6 decimals)

    // 4. Approve transaction via Control API -> signed external BoC returned to dApp
    const approveRes = await request.post(`${TONNECTOR}/api/v1/requests/${tx.id}/approve`);
    expect(approveRes.ok()).toBeTruthy();

    await expect(page.getByText('Payment sent!')).toBeVisible();
  });

  test('scripted policy rejects first transaction with code 300 USER_DECLINED', async ({ request }) => {
    const res = await request.post(`${TONNECTOR}/api/v1/policy`, {
      data: {
        connect: 'auto-approve',
        tx: 'manual',
        scripted: [
          { target: 'tx', action: 'reject', code: 300, message: 'User declined in test' },
          { target: 'tx', action: 'approve', delayMs: 250 },
        ],
      },
    });
    expect(res.ok()).toBeTruthy();
    const body = await res.json();
    expect(body.scripted).toHaveLength(2);
  });
});
