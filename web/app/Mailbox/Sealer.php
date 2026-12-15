<?php

namespace App\Mailbox;

/**
 * Seals mailbox passwords with AES-256-GCM. The account id is bound in as
 * additional data, so a sealed password copied onto another mailbox does not
 * open. Stored form: v1.<key id>.<iv>.<tag>.<ciphertext> (base64url parts).
 *
 * Keys: MAILBOX_SECRET_KEY (32 bytes, base64) and, during a change,
 * MAILBOX_SECRET_KEY_PREVIOUS. Without a key nothing is sealed or opened.
 */
final class Sealer
{
    private const CIPHER = 'aes-256-gcm';

    /** @var array<string, string> key id => raw key; the current key first */
    private array $keys = [];

    private ?string $problem = null;

    public function __construct(?string $key, ?string $previous = null)
    {
        foreach ([$key, $previous] as $i => $encoded) {
            if ($encoded === null || trim($encoded) === '') {
                if ($i === 0) {
                    $this->problem = 'MAILBOX_SECRET_KEY is not set on the server.';
                }

                continue;
            }
            $raw = base64_decode(preg_replace('/^base64:/', '', trim($encoded)), true);
            if ($raw === false || strlen($raw) !== 32) {
                $this->problem = ($i === 0 ? 'MAILBOX_SECRET_KEY' : 'MAILBOX_SECRET_KEY_PREVIOUS').' must be 32 random bytes in base64 (openssl rand -base64 32).';
                $this->keys = [];

                return;
            }
            $this->keys[self::keyId($raw)] = $raw;
        }
    }

    public static function fromConfig(): self
    {
        return new self(config('mailbox.secret_key'), config('mailbox.previous_key'));
    }

    /** Null when sealing works; else what is wrong, in plain words (never the key). */
    public function problem(): ?string
    {
        return $this->keys === [] ? ($this->problem ?? 'MAILBOX_SECRET_KEY is not set on the server.') : $this->problem;
    }

    public function ready(): bool
    {
        return $this->problem() === null;
    }

    public function seal(string $plain, int $accountId): string
    {
        $this->mustBeReady();
        $id = array_key_first($this->keys);
        $iv = random_bytes(12);
        $tag = '';
        $ct = openssl_encrypt($plain, self::CIPHER, $this->keys[$id], OPENSSL_RAW_DATA, $iv, $tag, self::aad($accountId), 16);
        if ($ct === false) {
            throw new SealException('The password could not be sealed.');
        }

        return implode('.', ['v1', $id, self::b64($iv), self::b64($tag), self::b64($ct)]);
    }

    public function open(string $sealed, int $accountId): string
    {
        $this->mustBeReady();
        $parts = explode('.', $sealed);
        if (count($parts) !== 5 || $parts[0] !== 'v1') {
            throw new SealException('The stored password is not in a form this server reads. Type the password again.');
        }
        [, $id, $iv, $tag, $ct] = $parts;
        if (! isset($this->keys[$id])) {
            throw new SealException('The stored password was sealed with a key this server no longer has. Type the password again.');
        }
        $plain = openssl_decrypt(self::unb64($ct), self::CIPHER, $this->keys[$id], OPENSSL_RAW_DATA, self::unb64($iv), self::unb64($tag), self::aad($accountId));
        if ($plain === false) {
            throw new SealException('The stored password does not open. Type the password again.');
        }

        return $plain;
    }

    /** True when the password was sealed with the previous key and should be sealed again. */
    public function needsReseal(string $sealed): bool
    {
        $parts = explode('.', $sealed);

        return count($parts) === 5 && $parts[1] !== array_key_first($this->keys);
    }

    private function mustBeReady(): void
    {
        if (! $this->ready()) {
            throw new SealException((string) $this->problem());
        }
    }

    private static function keyId(string $raw): string
    {
        return substr(hash('sha256', 'mailbox-key:'.$raw), 0, 8);
    }

    private static function aad(int $accountId): string
    {
        return 'mail_account:'.$accountId;
    }

    private static function b64(string $s): string
    {
        return rtrim(strtr(base64_encode($s), '+/', '-_'), '=');
    }

    private static function unb64(string $s): string
    {
        return (string) base64_decode(strtr($s, '-_', '+/'), true);
    }
}
