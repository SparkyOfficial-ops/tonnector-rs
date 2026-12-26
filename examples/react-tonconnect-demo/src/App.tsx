import React, { useEffect, useRef, useState } from 'react';
import { TonConnectUI } from '@tonconnect/ui';
import { Address, beginCell } from '@ton/core';

const TONNECTOR_BASE = import.meta.env.VITE_TONNECTOR_URL || 'http://127.0.0.1:8080';

function buildUsdtTransferBoc(destination: string, usdtUnits: bigint): string {
  const cell = beginCell()
    .storeUint(0x0f8a7ea5, 32) // TEP-74 Jetton Transfer
    .storeUint(1, 64)          // query_id
    .storeCoins(usdtUnits)     // 10_000_000 = 10 USDT (6 decimals)
    .storeAddress(Address.parse(destination))
    .storeAddress(null)
    .storeBit(false)
    .storeCoins(1n)
    .storeBit(false)
    .endCell();
  return cell.toBoc().toString('base64');
}

export function App() {
  const uiRef = useRef<TonConnectUI | null>(null);
  const [address, setAddress] = useState<string | null>(null);
  const [proofOk, setProofOk] = useState(false);
  const [status, setStatus] = useState<string>('Disconnected');

  useEffect(() => {
    const ui = new TonConnectUI({
      manifestUrl: `${window.location.origin}/tonconnect-manifest.json`,
      walletsListConfiguration: {
        includeWallets: [
          {
            appName: 'tonnector',
            name: 'Tonnector Mock',
            imageUrl: `${TONNECTOR_BASE}/icon.png`,
            universalLink: `${TONNECTOR_BASE}/tc`,
            bridgeUrl: `${TONNECTOR_BASE}/bridge`,
            platforms: ['chrome', 'firefox', 'safari', 'macos', 'windows', 'linux'],
          },
        ],
      },
    });
    ui.setConnectRequestParameters({
      state: 'ready',
      value: { tonProof: 'demo-login-challenge-2026' },
    });
    ui.onStatusChange((wallet) => {
      if (wallet) {
        setAddress(wallet.account.address);
        setProofOk(Boolean(wallet.connectItems?.tonProof));
        setStatus('Connected');
      } else {
        setAddress(null);
        setProofOk(false);
        setStatus('Disconnected');
      }
    });
    uiRef.current = ui;
  }, []);

  const connect = () => uiRef.current?.openModal();

  const pay10Usdt = async () => {
    if (!uiRef.current) return;
    setStatus('Waiting for signature...');
    try {
      const jettonWallet = 'EQAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAM9c';
      await uiRef.current.sendTransaction({
        validUntil: Math.floor(Date.now() / 1000) + 300,
        messages: [
          {
            address: jettonWallet,
            amount: '50000000',
            payload: buildUsdtTransferBoc(jettonWallet, 10_000_000n),
          },
        ],
      });
      setStatus('Payment sent!');
    } catch (err: unknown) {
      setStatus(`Tx failed: ${err instanceof Error ? err.message : String(err)}`);
    }
  };

  return (
    <main style={{ maxWidth: 520, margin: '0 auto' }}>
      <h1>Tonnector Demo dApp</h1>
      <p>Status: <strong>{status}</strong></p>
      {address ? (
        <div>
          <p>Wallet: <code>{address}</code></p>
          <p>ton_proof: <strong>{proofOk ? 'Verified' : 'None'}</strong></p>
          <button onClick={pay10Usdt}>Pay 10 USDT</button>
        </div>
      ) : (
        <button onClick={connect}>Connect Wallet</button>
      )}
    </main>
  );
}
