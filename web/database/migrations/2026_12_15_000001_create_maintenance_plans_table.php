<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Schema;

// Maintenance plans (Client Site Monitor): the tiers sold to clients. The
// three rows start without a price; the owner sets names and prices in
// /admin/plans. A plan's interval sets how often a site's home page is checked.
return new class extends Migration
{
    public function up(): void
    {
        Schema::create('maintenance_plans', function (Blueprint $table) {
            $table->id();
            $table->string('code', 40)->unique();
            $table->string('name', 80);
            $table->decimal('monthly_fee', 12, 2)->nullable();
            $table->string('currency', 3)->default('TZS');
            $table->unsignedInteger('http_interval_seconds')->default(300);
            $table->json('features')->nullable();
            $table->boolean('active')->default(true);
            $table->unsignedSmallInteger('sort')->default(0);
            $table->timestamps();
        });

        $now = now();
        DB::table('maintenance_plans')->insert([
            ['code' => 'basic', 'name' => 'Basic Care', 'http_interval_seconds' => 300, 'sort' => 1, 'created_at' => $now, 'updated_at' => $now],
            ['code' => 'standard', 'name' => 'Standard Care', 'http_interval_seconds' => 60, 'sort' => 2, 'created_at' => $now, 'updated_at' => $now],
            ['code' => 'premium', 'name' => 'Premium Care', 'http_interval_seconds' => 60, 'sort' => 3, 'created_at' => $now, 'updated_at' => $now],
        ]);
    }

    public function down(): void
    {
        Schema::dropIfExists('maintenance_plans');
    }
};
