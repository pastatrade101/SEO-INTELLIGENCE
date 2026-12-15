<?php

namespace App\Mailbox\Provider;

/** The dev and test mailbox's IDLE: compares the folder with how it looked at the last call. */
final class FakeWatch implements MailWatch
{
    private array $seen;

    public function __construct(private readonly FakeProvider $provider, private readonly string $key, private readonly string $folder)
    {
        $this->seen = $this->look();
    }

    public function stream()
    {
        return null;
    }

    public function changes(): array
    {
        $now = $this->look();
        $was = $this->seen;
        $this->seen = $now;
        if ($now['uidnext'] > $was['uidnext']) {
            return ['new'];
        }

        return $now === $was ? [] : ['changed'];
    }

    public function renew(): array
    {
        return $this->changes();
    }

    public function close(): void {}

    private function look(): array
    {
        $f = $this->provider->load($this->key)['folders'][$this->folder] ?? ['uidnext' => 0, 'messages' => []];

        return ['uidnext' => (int) $f['uidnext'], 'state' => md5(json_encode(array_map(fn ($m) => $m['flags'], $f['messages'])))];
    }
}
