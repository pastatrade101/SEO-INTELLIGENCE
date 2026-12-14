<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

// Client sites (Client Site Monitor): one row per watched website, with its
// plan. engine_website_id is the website in the engine's maintenance
// organization; its monitors and incidents live there.
return new class extends Migration
{
    public function up(): void
    {
        Schema::create('client_sites', function (Blueprint $table) {
            $table->id();
            $table->foreignId('client_id')->constrained()->cascadeOnDelete();
            $table->foreignId('plan_id')->nullable()->constrained('maintenance_plans')->nullOnDelete();
            $table->string('url', 300);
            $table->string('host', 253);
            $table->uuid('engine_website_id')->unique();
            $table->string('status', 12)->default('active');
            $table->date('started_on')->nullable();
            $table->date('renews_on')->nullable();
            $table->decimal('fee_override', 12, 2)->nullable();
            $table->text('notes')->nullable();
            $table->timestamps();
            $table->index('status');
        });
    }

    public function down(): void
    {
        Schema::dropIfExists('client_sites');
    }
};
