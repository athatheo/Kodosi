FROM --platform=$BUILDPLATFORM mcr.microsoft.com/dotnet/sdk:11.0.101@sha256:2a660309f71c98a08ed4f643fa97af262918c1ceb692121c05b08ad9b5e36e01 AS build
WORKDIR /source
COPY --link Directory.Build.props Directory.Packages.props NuGet.Config ./
COPY --link src/Kodosi.Host/Kodosi.Host.csproj src/Kodosi.Host/packages.lock.json src/Kodosi.Host/
RUN dotnet restore src/Kodosi.Host/Kodosi.Host.csproj --locked-mode
COPY --link src/Kodosi.Host/ src/Kodosi.Host/
RUN dotnet publish src/Kodosi.Host/Kodosi.Host.csproj --configuration Release --no-restore --output /app/publish /p:UseAppHost=false

FROM mcr.microsoft.com/dotnet/aspnet:11.0.1@sha256:5cc5fe85eb117efd296c76547c44d24ff2aea1e90000a881f0a1c15748efda60 AS runtime
WORKDIR /app
RUN apt-get update && apt-get install -y --no-install-recommends curl && rm -rf /var/lib/apt/lists/*
COPY --link --from=build /app/publish/ ./
USER $APP_UID
EXPOSE 8080 3478/udp
ENTRYPOINT ["dotnet", "Kodosi.Host.dll"]
