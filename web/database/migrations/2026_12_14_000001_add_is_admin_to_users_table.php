<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

return new class extends Migration
{
    public function up(): void
    {
        // Admins sign in with their Supabase Auth account (the self-hosted
        // Supabase); the password lives there, not here. A row here marks a
        // Supabase user as an admin: `php artisan admin:grant <uid>`.
        Schema::table('users', function (Blueprint $table) {
            $table->uuid('supabase_id')->nullable()->unique();
            $table->boolean('is_admin')->default(false);
            $table->string('password')->nullable()->change();
        });
    }

    public function down(): void
    {
        Schema::table('users', function (Blueprint $table) {
            $table->dropUnique(['supabase_id']);
            $table->dropColumn(['supabase_id', 'is_admin']);
        });
    }
};
