<?php

namespace App\Console\Commands;

use App\Models\User;
use Illuminate\Console\Command;
use Illuminate\Support\Str;

/**
 * Lets a Supabase Auth user into /admin. Create the user (and set or reset
 * the password) in Supabase Studio, Authentication → Users; copy its UID here.
 * No password is ever given to this app.
 */
class GrantAdmin extends Command
{
    protected $signature = 'admin:grant
        {uid : The user\'s UID in Supabase (Authentication → Users)}
        {--email= : The user\'s e-mail address, as in Supabase}
        {--revoke : Take the admin rights away instead}';

    protected $description = 'Let a Supabase Auth user sign in to /admin (or, with --revoke, stop them)';

    public function handle(): int
    {
        $uid = strtolower(trim((string) $this->argument('uid')));
        if (! Str::isUuid($uid)) {
            $this->error('That is not a Supabase UID. Copy it from Supabase Studio: Authentication → Users.');

            return self::FAILURE;
        }
        $user = User::query()->where('supabase_id', $uid)->first();

        if ($this->option('revoke')) {
            if ($user === null || ! $user->is_admin) {
                $this->info("$uid is not an admin.");

                return self::SUCCESS;
            }
            $user->forceFill(['is_admin' => false])->save();
            $this->info("$user->email can no longer open /admin.");

            return self::SUCCESS;
        }

        $email = strtolower(trim((string) ($this->option('email') ?? $user?->email ?? $this->ask('E-mail address (as in Supabase)'))));
        if (! filter_var($email, FILTER_VALIDATE_EMAIL)) {
            $this->error('Give the e-mail address the user has in Supabase.');

            return self::FAILURE;
        }
        $user ??= User::query()->where('email', $email)->whereNull('supabase_id')->first() ?? new User(['name' => 'Admin']);
        $user->forceFill(['supabase_id' => $uid, 'email' => $email, 'is_admin' => true])->save();
        $this->info("$email can now sign in at ".route('admin.login').' with their Supabase password.');

        return self::SUCCESS;
    }
}
