<?php

namespace App\Mailbox\Provider;

use Webklex\PHPIMAP\Config;
use Webklex\PHPIMAP\Connection\Protocols\ImapProtocol;
use Webklex\PHPIMAP\Exceptions\ConnectionFailedException;

/**
 * The IMAP protocol from webklex/php-imap, with its own socket: it connects
 * to the address Hosts checked, verifies the certificate against the
 * server's name, and allows TLS 1.2 and 1.3 only. Debug output stays off, so
 * no command (the LOGIN line included) is ever printed.
 */
final class ImapWire extends ImapProtocol
{
    private string $peerName = '';

    public static function make(string $peerName, string $security, int $timeout): self
    {
        $wire = new self(Config::make([]), true, $security === 'ssl' || $security === 'starttls' ? $security : false);
        $wire->peerName = $peerName;
        $wire->setConnectionTimeout($timeout);

        return $wire;
    }

    /** Tests: a wire over a stream whose other end plays the server. */
    public static function overStream($stream): self
    {
        $wire = new self(Config::make([]), false, false);
        $wire->stream = $stream;

        return $wire;
    }

    public function createStream($transport, string $host, int $port, int $timeout)
    {
        $context = stream_context_create(['ssl' => [
            'peer_name' => $this->peerName,
            'verify_peer' => true,
            'verify_peer_name' => true,
            'allow_self_signed' => false,
            'SNI_enabled' => true,
            'crypto_method' => $this->getCryptoMethod(),
        ]]);
        $target = str_contains($host, ':') ? "[{$host}]" : $host;
        $errno = 0;
        $errstr = '';
        $stream = @stream_socket_client("{$transport}://{$target}:{$port}", $errno, $errstr, $timeout, STREAM_CLIENT_CONNECT, $context);
        if (! $stream) {
            $tls = error_get_last()['message'] ?? '';
            throw new ConnectionFailedException(trim($errstr.' '.$tls), $errno);
        }
        stream_set_timeout($stream, $timeout);

        return $stream;
    }

    public function getCryptoMethod(): int
    {
        return STREAM_CRYPTO_METHOD_TLSv1_2_CLIENT | STREAM_CRYPTO_METHOD_TLSv1_3_CLIENT;
    }

    /** UID STORE/MOVE/COPY/EXPUNGE on a set of UIDs, which the library only offers for ranges. */
    public function uidCommand(string $command, array $tokens): void
    {
        $this->requestAndResponse('UID '.$command, $tokens, true);
    }
}
